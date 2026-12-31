//! OSC 7501 "Program Status Protocol" records.
//!
//! A program reports its status with
//! `ESC ] 7501 ; state=<s>[:kind=..][:app=..][:progress=..][:id=a/b][:msg=<b64>][:title=<b64>] ST`.
//! Each report sets one record, addressed by a hierarchical id (`""` is the
//! root). `state=clear` removes a record and its children. The pane keeps up
//! to [`MAX_RECORDS`] records; their summary drives the pane's agent state.

use std::collections::BTreeMap;

use base64::Engine as _;

use crate::detect::{parse_agent_label, AgentState, ProgramStatus};

/// Most records one terminal keeps; reports for new ids beyond it are dropped.
pub const MAX_RECORDS: usize = 256;
/// Longest whole sequence (`ESC ] 7501 ; … ST`) accepted, in bytes.
pub const MAX_SEQUENCE_BYTES: usize = 4096;
const MAX_ID_BYTES: usize = 128;
const MAX_ID_DEPTH: usize = 8;
const MAX_APP_BYTES: usize = 64;
const MAX_TEXT_CHARS: usize = 512;
const MAX_KEY_BYTES: usize = 16;

/// The state of one program status record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramState {
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

impl ProgramState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Error => "error",
        }
    }

    /// Higher is more urgent: the pane shows its most urgent record.
    fn urgency(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Done => 1,
            Self::Working => 2,
            Self::Error => 3,
            Self::Blocked => 4,
        }
    }

    /// Working and blocked last only while the program runs.
    pub fn is_transient(self) -> bool {
        matches!(self, Self::Idle | Self::Working | Self::Blocked)
    }

    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Error)
    }

    fn agent_state(self) -> AgentState {
        match self {
            Self::Working => AgentState::Working,
            Self::Blocked => AgentState::Blocked,
            Self::Idle | Self::Done | Self::Error => AgentState::Idle,
        }
    }
}

/// Why a blocked program waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockedKind {
    Permission,
    Question,
    Auth,
}

impl BlockedKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Auth => "auth",
        }
    }
}

/// One status record a program reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramStatusRecord {
    /// Hierarchical id, `""` for the root record, else like `build/test`.
    pub id: String,
    pub state: ProgramState,
    pub kind: Option<BlockedKind>,
    pub app: Option<String>,
    pub progress: Option<u8>,
    pub message: Option<String>,
    pub title: Option<String>,
}

/// A record kept for a terminal: the report plus whether a person saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProgramStatusRecord {
    pub record: ProgramStatusRecord,
    /// Done/error records stay listed until seen (the pane was focused).
    pub seen: bool,
    /// Unix milliseconds of the last report for this id.
    pub updated_at_ms: u64,
}

/// One parsed OSC 7501 report, or a shell prompt that ends transient records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramStatusUpdate {
    Set(ProgramStatusRecord),
    /// `state=clear`: remove the record with this id and all its children.
    Clear {
        id: String,
    },
    /// An OSC 133 A prompt after a status report: working/blocked records end.
    PromptStart,
}

impl ProgramStatusUpdate {
    /// The root status this update reports, for callers that only track the
    /// root (`None` when it does not address the root).
    pub fn root_status(&self) -> Option<Option<ProgramStatus>> {
        match self {
            Self::Set(record) if record.id.is_empty() => Some(Some(ProgramStatus {
                state: record.state.agent_state(),
                agent: record.app.as_deref().and_then(parse_agent_label),
            })),
            Self::Clear { id } if id.is_empty() => Some(None),
            _ => None,
        }
    }
}

/// Parses the payload after `7501;`. `None` rejects the whole sequence.
pub fn parse_program_status_payload(payload: &[u8]) -> Option<ProgramStatusUpdate> {
    const FRAMING: usize = b"\x1b]7501;".len() + b"\x1b\\".len();
    if payload.len() + FRAMING > MAX_SEQUENCE_BYTES || payload.iter().any(u8::is_ascii_control) {
        return None;
    }
    let text = std::str::from_utf8(payload).ok()?;
    let mut state = None;
    let mut record = ProgramStatusRecord {
        id: String::new(),
        state: ProgramState::Idle,
        kind: None,
        app: None,
        progress: None,
        message: None,
        title: None,
    };
    for pair in text.split(':') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if key.len() > MAX_KEY_BYTES {
            return None;
        }
        match key {
            "state" => state = Some(value),
            "id" => record.id = parse_id(value)?,
            "kind" if value.is_empty() => {}
            "kind" => {
                record.kind = Some(match value {
                    "permission" => BlockedKind::Permission,
                    "question" => BlockedKind::Question,
                    "auth" => BlockedKind::Auth,
                    _ => return None,
                })
            }
            "app" if value.len() > MAX_APP_BYTES => return None,
            "app" => record.app = (!value.is_empty()).then(|| value.to_string()),
            "progress" if value.is_empty() => {}
            "progress" => {
                let progress = value.parse::<u8>().ok().filter(|p| *p <= 100)?;
                record.progress = Some(progress);
            }
            "msg" => record.message = decode_text(value)?,
            "title" => record.title = decode_text(value)?,
            // Unknown keys are reserved for later versions of the protocol.
            _ => {}
        }
    }
    record.state = match state? {
        "idle" => ProgramState::Idle,
        "working" => ProgramState::Working,
        "blocked" => ProgramState::Blocked,
        "done" => ProgramState::Done,
        "error" | "failed" => ProgramState::Error,
        "clear" => return Some(ProgramStatusUpdate::Clear { id: record.id }),
        _ => return None,
    };
    if record.state != ProgramState::Working {
        record.progress = None;
    }
    if record.state != ProgramState::Blocked {
        record.kind = None;
    }
    Some(ProgramStatusUpdate::Set(record))
}

/// `a/b/c`: each segment non-empty ASCII alphanumerics, `-`, `_` or `.`.
fn parse_id(value: &str) -> Option<String> {
    if value.is_empty() {
        return Some(String::new());
    }
    if value.len() > MAX_ID_BYTES || value.split('/').count() > MAX_ID_DEPTH {
        return None;
    }
    value
        .split('/')
        .all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
        .then(|| value.to_string())
}

/// Base64 (standard or URL-safe, padding optional) of UTF-8 without control
/// characters. `Some(None)` for an empty value; `None` rejects the sequence.
fn decode_text(value: &str) -> Option<Option<String>> {
    if value.is_empty() {
        return Some(None);
    }
    use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
    let unpadded = value.trim_end_matches('=');
    let bytes = STANDARD_NO_PAD
        .decode(unpadded)
        .or_else(|_| URL_SAFE_NO_PAD.decode(unpadded))
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    if text.chars().any(char::is_control) || text.chars().count() > MAX_TEXT_CHARS {
        return None;
    }
    Some((!text.is_empty()).then_some(text))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_same_or_child(id: &str, parent: &str) -> bool {
    parent.is_empty()
        || id == parent
        || (id.len() > parent.len()
            && id.starts_with(parent)
            && id.as_bytes()[parent.len()] == b'/')
}

/// The status records one terminal keeps, keyed by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProgramStatusRecords {
    records: BTreeMap<String, StoredProgramStatusRecord>,
}

impl ProgramStatusRecords {
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &StoredProgramStatusRecord> {
        self.records.values()
    }

    #[cfg(test)]
    pub fn get(&self, id: &str) -> Option<&StoredProgramStatusRecord> {
        self.records.get(id)
    }

    /// Applies one update; true when the records changed.
    pub fn apply(&mut self, update: &ProgramStatusUpdate) -> bool {
        match update {
            ProgramStatusUpdate::Set(record) => {
                if let Some(stored) = self.records.get_mut(&record.id) {
                    if stored.record == *record {
                        return false;
                    }
                    if record.state.is_finished() {
                        stored.seen = false;
                    }
                    stored.record = record.clone();
                    stored.updated_at_ms = now_ms();
                    return true;
                }
                if self.records.len() >= MAX_RECORDS {
                    return false;
                }
                self.records.insert(
                    record.id.clone(),
                    StoredProgramStatusRecord {
                        record: record.clone(),
                        seen: !record.state.is_finished(),
                        updated_at_ms: now_ms(),
                    },
                );
                true
            }
            ProgramStatusUpdate::Clear { id } => {
                let before = self.records.len();
                self.records.retain(|key, _| !is_same_or_child(key, id));
                self.records.len() != before
            }
            ProgramStatusUpdate::PromptStart => self.clear_transient(),
        }
    }

    /// The program exited or the shell prompt returned: working, blocked and
    /// idle records end; done/error stay until seen.
    pub fn clear_transient(&mut self) -> bool {
        let before = self.records.len();
        self.records
            .retain(|_, stored| !stored.record.state.is_transient());
        self.records.len() != before
    }

    /// Marks every record seen. With `drop_finished` (no live program owns the
    /// records any more) seen done/error records are removed. True when changed.
    pub fn mark_seen(&mut self, drop_finished: bool) -> bool {
        let mut changed = false;
        for stored in self.records.values_mut() {
            changed |= !stored.seen;
            stored.seen = true;
        }
        if drop_finished {
            let before = self.records.len();
            self.records
                .retain(|_, stored| !stored.record.state.is_finished());
            changed |= self.records.len() != before;
        }
        changed
    }

    /// True while a done/error record waits to be seen.
    pub fn has_unseen_finished(&self) -> bool {
        self.records
            .values()
            .any(|stored| !stored.seen && stored.record.state.is_finished())
    }

    /// The record the pane shows: the most urgent, the root winning ties.
    pub fn headline(&self) -> Option<&StoredProgramStatusRecord> {
        self.records.values().max_by(|a, b| {
            a.record
                .state
                .urgency()
                .cmp(&b.record.state.urgency())
                .then_with(|| b.record.id.len().cmp(&a.record.id.len()))
                .then_with(|| b.record.id.cmp(&a.record.id))
        })
    }

    /// The pane-level status these records report, `None` without records.
    pub fn summary(&self) -> Option<ProgramStatus> {
        let headline = self.headline()?;
        let app = self
            .records
            .get("")
            .and_then(|root| root.record.app.as_deref())
            .or(headline.record.app.as_deref());
        Some(ProgramStatus {
            state: headline.record.state.agent_state(),
            agent: app.and_then(parse_agent_label),
        })
    }

    /// The app name the records give (root first), for labels.
    pub fn app_name(&self) -> Option<&str> {
        self.records
            .get("")
            .and_then(|root| root.record.app.as_deref())
            .or_else(|| self.headline().and_then(|h| h.record.app.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(text: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(text)
    }

    fn set(payload: &str) -> ProgramStatusRecord {
        match parse_program_status_payload(payload.as_bytes()) {
            Some(ProgramStatusUpdate::Set(record)) => record,
            other => panic!("{payload}: {other:?}"),
        }
    }

    #[test]
    fn parses_every_field() {
        let record = set(&format!(
            "state=working:app=cargo:progress=42:id=build/test:msg={}:title={}",
            b64("compiling ✓"),
            b64("Build")
        ));
        assert_eq!(record.id, "build/test");
        assert_eq!(record.state, ProgramState::Working);
        assert_eq!(record.app.as_deref(), Some("cargo"));
        assert_eq!(record.progress, Some(42));
        assert_eq!(record.message.as_deref(), Some("compiling ✓"));
        assert_eq!(record.title.as_deref(), Some("Build"));

        let blocked = set("state=blocked:kind=question");
        assert_eq!(blocked.kind, Some(BlockedKind::Question));
        assert_eq!(set("state=failed").state, ProgramState::Error);
        assert_eq!(set("state=error").state, ProgramState::Error);
        assert_eq!(set("state=done:progress=50").progress, None);
        assert_eq!(set("state=working:kind=auth").kind, None);
        // Unpadded and URL-safe base64 both decode.
        assert_eq!(
            set(&format!(
                "state=done:msg={}",
                b64("ok?").trim_end_matches('=')
            ))
            .message,
            Some("ok?".into())
        );
        assert_eq!(
            parse_program_status_payload(b"state=clear:id=build"),
            Some(ProgramStatusUpdate::Clear { id: "build".into() })
        );
        assert_eq!(
            parse_program_status_payload(b"state=idle:future=1:x"),
            Some(ProgramStatusUpdate::Set(ProgramStatusRecord {
                id: String::new(),
                state: ProgramState::Idle,
                kind: None,
                app: None,
                progress: None,
                message: None,
                title: None,
            }))
        );
    }

    #[test]
    fn rejects_malformed_input() {
        let bad: Vec<Vec<u8>> = vec![
            b"".to_vec(),
            b"app=x".to_vec(),
            b"state=bogus".to_vec(),
            b"state=WORKING".to_vec(),
            b"state=working:progress=101".to_vec(),
            b"state=working:progress=-1".to_vec(),
            b"state=working:progress=4x".to_vec(),
            b"state=blocked:kind=coffee".to_vec(),
            b"state=done:id=/a".to_vec(),
            b"state=done:id=a//b".to_vec(),
            b"state=done:id=a/".to_vec(),
            b"state=done:id=a b".to_vec(),
            b"state=done:id=1/2/3/4/5/6/7/8/9".to_vec(),
            format!("state=done:id={}", "a".repeat(200)).into_bytes(),
            format!("state=done:app={}", "a".repeat(65)).into_bytes(),
            format!("state=done:{}=1", "k".repeat(17)).into_bytes(),
            b"state=done:msg=!!!notbase64".to_vec(),
            format!("state=done:msg={}", b64("bell\x07")).into_bytes(),
            format!("state=done:title={}", b64("line\nbreak")).into_bytes(),
            format!(
                "state=done:msg={}",
                base64::engine::general_purpose::STANDARD.encode([0xff, 0xfe])
            )
            .into_bytes(),
            b"state=done\x1b".to_vec(),
            b"state=\xffdone".to_vec(),
            format!("state=done:msg={}", b64(&"x".repeat(3100))).into_bytes(),
        ];
        for payload in bad {
            assert_eq!(
                parse_program_status_payload(&payload),
                None,
                "{:?}",
                String::from_utf8_lossy(&payload)
            );
        }
    }

    #[test]
    fn fuzzish_payloads_never_panic() {
        // A cheap deterministic generator over the protocol's alphabet.
        let alphabet = b"state=workingblockeddoneerrorclearidlekindappprogressidmsgtitle:=/0123456789+_-.?\xff\x00 ";
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..5000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let len = (seed % 96) as usize;
            let payload: Vec<u8> = (0..len)
                .map(|i| {
                    let x = seed.rotate_left(i as u32 * 7);
                    alphabet[(x % alphabet.len() as u64) as usize]
                })
                .collect();
            if let Some(ProgramStatusUpdate::Set(record)) = parse_program_status_payload(&payload) {
                assert!(record.progress.is_none_or(|p| p <= 100));
                assert!(parse_id(&record.id).is_some());
            }
        }
    }

    #[test]
    fn clear_removes_children_only() {
        let mut records = ProgramStatusRecords::default();
        for id in ["", "build", "build/test", "builder", "lint"] {
            records.apply(&ProgramStatusUpdate::Set(set(&format!(
                "state=working:id={id}"
            ))));
        }
        assert!(records.apply(&ProgramStatusUpdate::Clear { id: "build".into() }));
        let ids: Vec<_> = records.iter().map(|r| r.record.id.as_str()).collect();
        assert_eq!(ids, ["", "builder", "lint"]);
        assert!(records.apply(&ProgramStatusUpdate::Clear { id: String::new() }));
        assert!(records.is_empty());
    }

    #[test]
    fn record_cap_drops_new_ids() {
        let mut records = ProgramStatusRecords::default();
        for i in 0..MAX_RECORDS + 10 {
            records.apply(&ProgramStatusUpdate::Set(set(&format!(
                "state=working:id=r{i}"
            ))));
        }
        assert_eq!(records.len(), MAX_RECORDS);
        // Existing ids still update.
        assert!(records.apply(&ProgramStatusUpdate::Set(set("state=done:id=r0"))));
    }

    #[test]
    fn identical_reports_change_nothing() {
        let mut records = ProgramStatusRecords::default();
        let update = ProgramStatusUpdate::Set(set("state=blocked:kind=permission"));
        assert!(records.apply(&update));
        assert!(!records.apply(&update));
    }

    #[test]
    fn lifetimes_and_summary() {
        let mut records = ProgramStatusRecords::default();
        records.apply(&ProgramStatusUpdate::Set(set("state=done:id=a:app=pi")));
        records.apply(&ProgramStatusUpdate::Set(set("state=working:id=b")));
        records.apply(&ProgramStatusUpdate::Set(set("state=blocked:id=c")));
        let summary = records.summary().unwrap();
        assert_eq!(summary.state, AgentState::Blocked);
        assert_eq!(records.headline().unwrap().record.id, "c");

        assert!(records.apply(&ProgramStatusUpdate::PromptStart));
        let ids: Vec<_> = records.iter().map(|r| r.record.id.as_str()).collect();
        assert_eq!(ids, ["a"]);
        assert!(!records.get("a").unwrap().seen);
        assert_eq!(records.summary().unwrap().state, AgentState::Idle);

        assert!(records.mark_seen(false));
        assert!(records.get("a").unwrap().seen);
        assert!(records.mark_seen(true));
        assert!(records.is_empty());
        assert_eq!(records.summary(), None);
    }

    #[test]
    fn root_status_maps_only_root_updates() {
        let root = parse_program_status_payload(b"state=error:app=claude-code").unwrap();
        assert_eq!(
            root.root_status(),
            Some(Some(ProgramStatus {
                state: AgentState::Idle,
                agent: parse_agent_label("claude-code"),
            }))
        );
        let child = parse_program_status_payload(b"state=working:id=x").unwrap();
        assert_eq!(child.root_status(), None);
        let clear = parse_program_status_payload(b"state=clear").unwrap();
        assert_eq!(clear.root_status(), Some(None));
    }
}

//! The board's interrupt round (docs/agents.md "Agent state"): an
//! interrupted turn (esc, `agent_interrupt`) fires no Stop hook in Claude
//! Code, so nothing else would move the agent off `working`. Each round,
//! for every agent that is `working` (or `needs_input` on a hook's prompt),
//! look at the newest entries of its transcript; when the newest
//! conversational entry is its harness's interrupt marker, the agent is
//! `idle` with the text `interrupted`
//! ([`jg_core::SqliteLedger::set_interrupted`]).
//!
//! The markers:
//! - Claude Code: a user entry whose text starts `[Request interrupted by
//!   user` (`… by user]`, `… by user for tool use]`).
//! - Codex: an `event_msg` of type `turn_aborted`.
//! - Pi: an assistant message with `stopReason: "aborted"`.
//!
//! No false idle: only the newest conversational entry counts (a new
//! prompt's user entry hides an older marker), and the ledger ignores a
//! marker older than the agent's latest hook activity (a new prompt that
//! is not in the transcript yet).
//!
//! A transcript is read only when its size changed (its last 64 KiB).
use crate::project::Project;
use jg_core::agentstate::{AgentState, AgentStateRow};
use jg_hook::transcript::{self, Format, Homes, TranscriptFile};
use jg_proto::*;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// Bytes read from the end of a transcript.
pub const TAIL_BYTES: u64 = 64 * 1024;

/// What the round remembers between ticks.
#[derive(Default)]
pub struct Seen {
    /// Agent id → (session value, its transcript).
    located: HashMap<String, (String, TranscriptFile)>,
    /// Transcript → (size read, the marker found then).
    tails: HashMap<PathBuf, (u64, Option<i64>)>,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// What one transcript entry means for the interrupt check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// The interrupt marker, written at unix second `.0` (`None`: no
    /// readable timestamp).
    Marker(Option<i64>),
    /// A user or assistant entry: the conversation went on.
    Turn,
    /// Anything else (snapshots, metadata, token counts …).
    Other,
}

/// The unix second of the marker when the newest conversational entry of
/// `tail` (complete JSONL lines; a partial first line is skipped) is the
/// harness's interrupt marker with a timestamp; else `None`.
pub fn marker(format: Format, tail: &[u8]) -> Option<i64> {
    for line in tail.split(|b| *b == b'\n').rev() {
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        match entry(format, &v) {
            Entry::Other => continue,
            Entry::Turn => return None,
            Entry::Marker(at) => return at,
        }
    }
    None
}

fn entry(format: Format, v: &Value) -> Entry {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let at = timestamp(v);
    match format {
        Format::Claude => match s(v, "type").as_deref() {
            Some("user") => {
                let text = v
                    .pointer("/message/content")
                    .map(first_text)
                    .unwrap_or_default();
                if text
                    .trim_start()
                    .starts_with("[Request interrupted by user")
                {
                    Entry::Marker(at)
                } else {
                    Entry::Turn
                }
            }
            Some("assistant") => Entry::Turn,
            _ => Entry::Other,
        },
        Format::Codex => {
            let p = v.get("payload").unwrap_or(&Value::Null);
            match (s(v, "type").as_deref(), s(p, "type").as_deref()) {
                (Some("event_msg"), Some("turn_aborted")) => Entry::Marker(at),
                (Some("event_msg"), Some("user_message" | "agent_message")) => Entry::Turn,
                (Some("response_item"), _) => Entry::Turn,
                _ => Entry::Other,
            }
        }
        Format::Pi => {
            if s(v, "type").as_deref() != Some("message") {
                return Entry::Other;
            }
            let m = v.get("message").unwrap_or(&Value::Null);
            match (s(m, "role").as_deref(), s(m, "stopReason").as_deref()) {
                (Some("assistant"), Some("aborted")) => Entry::Marker(at.or(timestamp(m))),
                (Some("user" | "assistant" | "toolResult"), _) => Entry::Turn,
                _ => Entry::Other,
            }
        }
    }
}

/// The text of a message's content: the string, or its first text block.
fn first_text(c: &Value) -> String {
    match c {
        Value::String(t) => t.clone(),
        Value::Array(bs) => bs
            .iter()
            .find_map(|b| b.get("text").and_then(Value::as_str))
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    }
}

/// An entry's `timestamp`: RFC 3339, or unix milliseconds.
fn timestamp(v: &Value) -> Option<i64> {
    match v.get("timestamp")? {
        Value::String(t) => crate::report::parse_rfc3339(t),
        Value::Number(n) => n.as_i64().map(|ms| ms / 1000),
        _ => None,
    }
}

/// Whether the round looks at an agent in `state`.
fn open(state: Option<&AgentStateRow>) -> bool {
    state.is_some_and(|s| match s.state {
        AgentState::Working => true,
        AgentState::NeedsInput => s.detail.dialog.is_none(),
        _ => false,
    })
}

/// The last [`TAIL_BYTES`] of `path` (`len` bytes long), from the first
/// line start when it begins mid-file.
fn tail(path: &std::path::Path, len: u64) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let start = len.saturating_sub(TAIL_BYTES);
    let mut f = std::fs::File::open(path).ok()?;
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    f.take(len - start).read_to_end(&mut buf).ok()?;
    if start > 0 {
        let i = buf.iter().position(|b| *b == b'\n')?;
        buf.drain(..=i);
    }
    Some(buf)
}

/// One round over `agents`. Returns lines for the board's log.
pub fn tick(p: &Project, agents: &[AgentInfo]) -> Vec<String> {
    let mut guard = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = guard.get_or_insert_with(Seen::default);
    tick_with(p, agents, seen, &Homes::from_env())
}

/// [`tick`] with its memory and the harness homes given.
pub fn tick_with(p: &Project, agents: &[AgentInfo], seen: &mut Seen, homes: &Homes) -> Vec<String> {
    let mut log = Vec::new();
    seen.located
        .retain(|id, _| agents.iter().any(|a| &a.id == id));
    let Seen { located, tails } = &mut *seen;
    tails.retain(|path, _| located.values().any(|(_, f)| &f.path == path));
    for a in agents {
        if a.status == "gone" {
            continue;
        }
        let state = p.ledger.agent_state(&a.id).ok().flatten();
        if !open(state.as_ref()) {
            continue;
        }
        let Ok(Some(session)) = p.ledger.agent_session(&a.id) else {
            continue;
        };
        if !transcript::supported(&session.harness) {
            continue;
        }
        let file = match seen.located.get(&a.id) {
            Some((v, f)) if *v == session.value => f.clone(),
            _ => match transcript::locate(&session, homes) {
                Ok(f) => {
                    seen.located
                        .insert(a.id.clone(), (session.value.clone(), f.clone()));
                    f
                }
                Err(_) => continue,
            },
        };
        let Ok(len) = std::fs::metadata(&file.path).map(|m| m.len()) else {
            continue;
        };
        let at = match seen.tails.get(&file.path) {
            Some((l, m)) if *l == len => *m,
            _ => {
                let m = tail(&file.path, len).and_then(|t| marker(file.format, &t));
                seen.tails.insert(file.path.clone(), (len, m));
                m
            }
        };
        let Some(at) = at else {
            continue;
        };
        match p.ledger.set_interrupted(&a.id, at) {
            Ok(Some(_)) => log.push(format!("{}: turn interrupted, idle", a.name)),
            Ok(None) => {}
            Err(e) => log.push(format!("interrupt check of {}: {e}", a.name)),
        }
    }
    log
}

#[cfg(test)]
mod tests;

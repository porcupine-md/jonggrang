//! Who is calling (env) and how full its context is.
use jg_proto::{HookInput, Identity, Role};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Identity from the process environment (JG_AGENT, JG_ROLE, JG_ROOT). Root
/// falls back to the git toplevel of the current directory, then the cwd.
pub fn identity_from_env() -> Identity {
    identity_from_lookup(|k| std::env::var(k).ok(), None)
}

/// Like [`identity_from_env`] but the root fallback uses the payload's `cwd`
/// (Claude and Pi payloads both carry one).
pub fn identity_from_env_for_payload(raw: &str) -> Identity {
    let cwd = serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("cwd").and_then(|c| c.as_str()).map(PathBuf::from));
    identity_from_lookup(|k| std::env::var(k).ok(), cwd.as_deref())
}

/// Testable core: `lookup` reads an env var; `payload_cwd` is the session cwd
/// if known (else the process cwd).
pub fn identity_from_lookup(
    lookup: impl Fn(&str) -> Option<String>,
    payload_cwd: Option<&Path>,
) -> Identity {
    let get = |k: &str| {
        lookup(k)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let root = match get("JG_ROOT") {
        Some(r) => PathBuf::from(r),
        None => {
            let cwd = payload_cwd
                .map(Path::to_path_buf)
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_else(|| PathBuf::from("."));
            git_toplevel(&cwd).unwrap_or(cwd)
        }
    };
    Identity {
        agent: get("JG_AGENT"),
        role: get("JG_ROLE").and_then(|r| Role::parse(&r)),
        root,
    }
}

pub fn git_toplevel(dir: &Path) -> Option<PathBuf> {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !o.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// Default context budget (tokens) that context percentages are relative to
/// when nothing tells the model's real window (see [`resolve_budget`]).
pub const DEFAULT_CONTEXT_BUDGET: f32 = 200_000.0;
/// Context windows a model can have, smallest first: an inferred budget
/// steps up through these when the prompt outgrows it.
pub const KNOWN_WINDOWS: &[u64] = &[200_000, 1_000_000];
/// Model ids whose window the id itself tells: `(suffix, window)`, matched
/// case-insensitively at the end of the id (`opus[1m]`,
/// `claude-sonnet-5-5[1m]`). The one table to update for new models.
pub const MODEL_WINDOWS: &[(&str, u64)] = &[("[1m]", 1_000_000), ("-1m", 1_000_000)];
/// Only the transcript tail is scanned.
const TAIL_BYTES: u64 = 512 * 1024;

/// The tokens that count as 100 % context for one agent, and whether the
/// user set them (`context_budget`, `JG_CONTEXT_WINDOW`) or jonggrang
/// inferred them from the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub tokens: u64,
    pub explicit: bool,
}

impl Budget {
    /// `tokens` as a fraction of this budget. Never above 1.0 for an
    /// inferred budget ([`resolve_budget`] steps up first); an explicit one
    /// may be exceeded and says so.
    pub fn used(&self, tokens: u64) -> f32 {
        let f = tokens as f32 / self.tokens.max(1) as f32;
        if self.explicit {
            f
        } else {
            f.min(1.0)
        }
    }
}

/// The one rule for an agent's context budget (hook, `status --json`,
/// `team_status`, watchdog all go through it):
/// 1. `explicit` (`context_budget:` in the team file, or `JG_CONTEXT_WINDOW`);
/// 2. else the window the harness `reported`;
/// 3. else the window the `model` id tells ([`model_window`]);
/// 4. else [`DEFAULT_CONTEXT_BUDGET`];
///
/// and for 2–4, a prompt `observed` bigger than that window proves the
/// real window is bigger: step up to the next [`KNOWN_WINDOWS`] size (or
/// the observed size past the largest), so an inferred budget is never
/// exceeded.
pub fn resolve_budget(
    explicit: Option<u64>,
    reported: Option<u64>,
    model: Option<&str>,
    observed: Option<u64>,
) -> Budget {
    if let Some(t) = explicit.filter(|t| *t > 0) {
        return Budget {
            tokens: t,
            explicit: true,
        };
    }
    let base = reported
        .filter(|w| *w > 0)
        .or_else(|| model.and_then(model_window))
        .unwrap_or(DEFAULT_CONTEXT_BUDGET as u64);
    let seen = observed.unwrap_or(0);
    let tokens = if seen > base {
        KNOWN_WINDOWS
            .iter()
            .copied()
            .find(|w| *w >= seen)
            .unwrap_or(seen)
    } else {
        base
    };
    Budget {
        tokens,
        explicit: false,
    }
}

/// Fraction of the context budget in use, if the payload lets us know.
/// Pi: `context_used` (0..1, of its own window). Claude: current prompt
/// tokens from the transcript over the agent's [`resolve_budget`].
pub fn context_used(input: &HookInput, root: &Path) -> Option<f32> {
    context_report(input, root, None, None)
}

/// [`context_used`] for `agent` (its id), whose launch model is
/// `launch_model` if jonggrang recorded one. Records what it saw in the
/// agent's context state (`.jonggrang/context/<id>.json`) so readers
/// ([`agent_context`]) and the next hook use the same budget, and a window
/// once outgrown stays stepped up.
pub fn context_report(
    input: &HookInput,
    root: &Path,
    agent: Option<&str>,
    launch_model: Option<&str>,
) -> Option<f32> {
    if let Some(c) = input.raw.get("context_used").and_then(|v| v.as_f64()) {
        return Some(c as f32);
    }
    let path = input.raw.get("transcript_path")?.as_str()?;
    let prev = agent.and_then(|a| ContextState::load(root, a));
    let read = read_transcript(Path::new(path), prev.as_ref())?;
    // The live model: what the payload names (when the harness sends it),
    // else the newest assistant turn's model id in the transcript.
    let live = payload_model(&input.raw).or(read.model);
    let model = effective_model(launch_model, live.as_deref())
        .map(str::to_string)
        .or_else(|| prev.as_ref().and_then(|p| p.model.clone()));
    let reported = reported_window(&input.raw).or_else(|| prev.as_ref().and_then(|p| p.reported));
    let tokens = read.tokens;
    // A different model starts over: its window may be smaller.
    let peak = prev
        .as_ref()
        .filter(|p| p.model == model)
        .map_or(0, |p| p.peak)
        .max(tokens);
    let st = ContextState {
        tokens,
        peak,
        model,
        reported,
        live_model: live,
        transcript: Some(path.to_string()),
        offset: Some(read.offset),
    };
    if let Some(a) = agent {
        if prev.as_ref() != Some(&st) {
            st.save(root, a);
        }
    }
    Some(st.budget(explicit_budget(root)).used(tokens))
}

/// The model a hook payload names, if the harness sends one: `model` as a
/// string or as `{id}` (Claude Code's status-line shape).
pub fn payload_model(raw: &serde_json::Value) -> Option<String> {
    let m = raw.get("model")?;
    m.as_str()
        .or_else(|| m.get("id").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 200)
        .map(str::to_string)
}

/// The model family an id names (`opus`, `sonnet`, `haiku`, `fable`).
fn model_family(model: &str) -> Option<&'static str> {
    let m = model.to_ascii_lowercase();
    ["opus", "sonnet", "haiku", "fable"]
        .into_iter()
        .find(|f| m.contains(f))
}

/// The model an agent's budget follows: its `live` model (what it runs
/// now, after a `/model`) over its `launch` model. The launch id is kept
/// while the live one is the same family and tells no window itself, so a
/// launch alias like `opus[1m]` keeps its window when the transcript names
/// the plain API id (`claude-opus-5-5`).
pub fn effective_model<'a>(launch: Option<&'a str>, live: Option<&'a str>) -> Option<&'a str> {
    match (launch, live) {
        (l, None) => l,
        (None, v) => v,
        (Some(l), Some(v)) => {
            let same = match (model_family(l), model_family(v)) {
                (Some(a), Some(b)) => a == b,
                _ => {
                    let strip = |s: &str| {
                        let s = s.trim().to_ascii_lowercase();
                        MODEL_WINDOWS
                            .iter()
                            .find_map(|(suf, _)| s.strip_suffix(suf).map(str::to_string))
                            .unwrap_or(s)
                    };
                    strip(l) == strip(v)
                }
            };
            if same && model_window(v).is_none() {
                Some(l)
            } else {
                Some(v)
            }
        }
    }
}

/// What the hook last saw of one Claude agent's context.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContextState {
    /// The current prompt size (tokens).
    pub tokens: u64,
    /// The largest prompt seen on this model: what proves a bigger window.
    pub peak: u64,
    /// The model id (launch model, else the transcript's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The window the harness reported, if it ever did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported: Option<u64>,
    /// The model the agent runs now: the newest assistant turn's model id
    /// in its transcript (or the payload's), which follows `/model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_model: Option<String>,
    /// The transcript the hook read, and the byte offset it read up to
    /// (the end of its last complete line): the next hook reads only what
    /// was appended since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
}

impl ContextState {
    fn path(root: &Path, agent: &str) -> Option<PathBuf> {
        let ok = !agent.is_empty()
            && agent.len() <= 64
            && agent
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        ok.then(|| {
            root.join(".jonggrang")
                .join("context")
                .join(format!("{agent}.json"))
        })
    }

    /// `agent`'s recorded state, if any.
    pub fn load(root: &Path, agent: &str) -> Option<ContextState> {
        let text = std::fs::read_to_string(Self::path(root, agent)?).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Write it (atomically: parallel hooks of one agent race here). Fails
    /// open: the value is only a display and watchdog hint.
    pub fn save(&self, root: &Path, agent: &str) {
        let Some(p) = Self::path(root, agent) else {
            return;
        };
        let Some(dir) = p.parent() else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = dir.join(format!(".{agent}.{}.tmp", std::process::id()));
        let text = serde_json::to_string(self).unwrap_or_default();
        if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &p).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// The budget this state stands for ([`resolve_budget`]): of the live
    /// model over the recorded launch model (else the model in the state),
    /// as [`effective_model`] picks.
    pub fn budget_with(&self, explicit: Option<u64>, launch_model: Option<&str>) -> Budget {
        let model = effective_model(
            launch_model.or(self.model.as_deref()),
            self.live_model.as_deref(),
        );
        resolve_budget(
            explicit,
            self.reported,
            model,
            Some(self.peak.max(self.tokens)),
        )
    }

    fn budget(&self, explicit: Option<u64>) -> Budget {
        self.budget_with(explicit, None)
    }
}

/// One agent's context for readers (`status --json`, the board,
/// `team_status`): its current prompt tokens and budget, from the state
/// the hook recorded. `None` before the hook saw a Claude transcript.
pub fn agent_context(
    root: &Path,
    agent: &str,
    launch_model: Option<&str>,
) -> Option<(u64, Budget)> {
    let st = ContextState::load(root, agent)?;
    Some((
        st.tokens,
        st.budget_with(explicit_budget(root), launch_model),
    ))
}

/// The budget of an agent with no recorded context state: the explicit one,
/// else what its launch model tells, else the default.
pub fn agent_budget(root: &Path, agent: &str, launch_model: Option<&str>) -> Budget {
    match ContextState::load(root, agent) {
        Some(st) => st.budget_with(explicit_budget(root), launch_model),
        None => resolve_budget(explicit_budget(root), None, launch_model, None),
    }
}

/// The context window a hook payload reports, when the harness sends one:
/// `context_window.context_window_size` (Claude Code's status-line shape),
/// or a plain `context_window` / `context_window_size` number.
pub fn reported_window(raw: &serde_json::Value) -> Option<u64> {
    let cw = raw.get("context_window");
    cw.and_then(|v| v.get("context_window_size"))
        .and_then(|v| v.as_u64())
        .or_else(|| cw.and_then(|v| v.as_u64()))
        .or_else(|| raw.get("context_window_size").and_then(|v| v.as_u64()))
        .filter(|w| *w > 0)
}

/// The Claude session id of a transcript path (`…/<session-id>.jsonl`, as
/// the hook payload's `transcript_path` gives it): what `claude --resume`
/// takes. `None` for anything that does not look like one (a Pi session
/// file, a path without a plain id).
pub fn claude_session_id(transcript: &str) -> Option<String> {
    let p = Path::new(transcript);
    if p.extension()? != "jsonl" {
        return None;
    }
    let id = p.file_stem()?.to_str()?;
    let ok = !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        && !id.starts_with('-');
    ok.then(|| id.to_string())
}

/// The project-wide context budget in tokens: the explicit one
/// ([`explicit_budget`]), else [`DEFAULT_CONTEXT_BUDGET`]. Per agent, use
/// [`agent_budget`] / [`agent_context`]: they also know the model's window.
pub fn context_budget(root: &Path) -> f32 {
    explicit_budget(root).map_or(DEFAULT_CONTEXT_BUDGET, |t| t as f32)
}

/// The budget the user set: `JG_CONTEXT_WINDOW` if set, else
/// `context_budget:` of the running team's config (`.jonggrang/runtime.json`
/// `team_config`, else `<root>/jonggrang.yaml`, else the global one).
pub fn explicit_budget(root: &Path) -> Option<u64> {
    let env = std::env::var("JG_CONTEXT_WINDOW").ok();
    let team = team_config_path(root).and_then(|p| std::fs::read_to_string(p).ok());
    explicit_from(env.as_deref(), team.as_deref())
}

/// [`explicit_budget`] from its sources: the env value, then the team file text.
pub fn explicit_from(env: Option<&str>, team_yaml: Option<&str>) -> Option<u64> {
    let parse = |v: &str| {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|w| *w >= 1.0)
            .map(|w| w as u64)
    };
    if let Some(w) = env.and_then(parse) {
        return Some(w);
    }
    team_yaml.and_then(|src| {
        src.lines().find_map(|l| {
            let v = l.strip_prefix("context_budget:")?;
            parse(
                v.split('#')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(['"', '\'']),
            )
        })
    })
}

/// [`context_budget`] from its sources (explicit, else the default).
pub fn budget_from(env: Option<&str>, team_yaml: Option<&str>) -> f32 {
    explicit_from(env, team_yaml).map_or(DEFAULT_CONTEXT_BUDGET, |t| t as f32)
}

/// The team config the running team uses (same order as `jonggrang up`).
fn team_config_path(root: &Path) -> Option<PathBuf> {
    let recorded = std::fs::read_to_string(root.join(".jonggrang").join("runtime.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["team_config"].as_str().map(PathBuf::from));
    let global = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })
        .map(|b| b.join("jonggrang").join("jonggrang.yaml"));
    [recorded, Some(root.join("jonggrang.yaml")), global]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
}

/// Fraction of `budget` the transcript's current prompt uses.
pub fn claude_transcript_usage(path: &Path, budget: f32) -> Option<f32> {
    claude_transcript_tokens(path).map(|t| t as f32 / budget)
}

/// Current prompt size (tokens) of a Claude session, from its transcript:
/// the last main-thread assistant `message.usage` (input + cache read + cache
/// creation: the prompt that turn sent, not a running total). A
/// `compact_boundary` after it means the context was compacted since: its
/// `postTokens` (0 if absent). A transcript read whole without any usage (a
/// new session: fresh restart, `/clear`) is 0, so a previous session's value
/// is not kept. Sidechain and synthetic (`<synthetic>`, zero-usage) entries
/// are skipped. None when the file can't be read or its tail has nothing.
pub fn claude_transcript_tokens(path: &Path) -> Option<u64> {
    claude_transcript_context(path).map(|(t, _)| t)
}

/// [`claude_transcript_tokens`] and the newest main-thread assistant
/// model id in the tail (also from before a compaction: the model is the
/// same); `None` when the tail has none.
pub fn claude_transcript_context(path: &Path) -> Option<(u64, Option<String>)> {
    read_transcript(path, None).map(|r| (r.tokens, r.model))
}

/// What one transcript read found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptRead {
    /// The current prompt size (see [`claude_transcript_tokens`]).
    pub tokens: u64,
    /// The newest main-thread assistant model id.
    pub model: Option<String>,
    /// Where the next read starts: the end of the last complete line.
    pub offset: u64,
}

/// Read a Claude transcript, incrementally when `prev` read the same file:
/// only the bytes appended since its `offset`, keeping its tokens and live
/// model when they hold no newer turn. Otherwise (first read, another file,
/// a shrunk file, or more than the tail appended) the last
/// [`TAIL_BYTES`] are scanned.
pub fn read_transcript(path: &Path, prev: Option<&ContextState>) -> Option<TranscriptRead> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let same = prev.filter(|p| {
        p.transcript.as_deref() == path.to_str()
            && p.offset.is_some_and(|o| o <= len && len - o <= TAIL_BYTES)
    });
    if let Some(p) = same {
        let from = p.offset.unwrap_or(0);
        let mut buf = Vec::new();
        if from < len {
            f.seek(SeekFrom::Start(from)).ok()?;
            f.read_to_end(&mut buf).ok()?;
        }
        let end = complete_end(&buf);
        let scan = scan_transcript(&String::from_utf8_lossy(&buf[..end]));
        return Some(TranscriptRead {
            tokens: scan.tokens.unwrap_or(p.tokens),
            model: scan.model.or_else(|| p.live_model.clone()),
            offset: from + end as u64,
        });
    }
    let whole = len <= TAIL_BYTES;
    let start = if whole { 0 } else { len - TAIL_BYTES };
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let end = complete_end(&buf);
    let scan = scan_transcript(&String::from_utf8_lossy(&buf[..end]));
    let tokens = match scan.tokens {
        Some(t) => t,
        // A new session read whole: nothing used yet.
        None if whole => 0,
        None => return None,
    };
    Some(TranscriptRead {
        tokens,
        model: scan.model,
        offset: start + end as u64,
    })
}

/// The length of `buf` up to its last complete line: through the last
/// newline, or all of it when the unterminated rest is a whole JSON value.
fn complete_end(buf: &[u8]) -> usize {
    let nl = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    if nl < buf.len() && serde_json::from_slice::<serde_json::Value>(&buf[nl..]).is_ok() {
        buf.len()
    } else {
        nl
    }
}

struct Scan {
    tokens: Option<u64>,
    model: Option<String>,
}

/// Newest-first scan of transcript lines: the current prompt size (the
/// newest assistant usage, or a newer `compact_boundary`'s `postTokens`)
/// and the newest assistant model id.
fn scan_transcript(text: &str) -> Scan {
    let mut s = Scan {
        tokens: None,
        model: None,
    };
    for line in text.lines().rev() {
        if s.tokens.is_some() && s.model.is_some() {
            break;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v.get("isSidechain").and_then(|b| b.as_bool()) == Some(true) {
            continue;
        }
        let ty = v.get("type").and_then(|t| t.as_str());
        if ty == Some("system")
            && v.get("subtype").and_then(|t| t.as_str()) == Some("compact_boundary")
        {
            if s.tokens.is_none() {
                s.tokens = Some(
                    v.pointer("/compactMetadata/postTokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0),
                );
            }
            continue;
        }
        if ty != Some("assistant") {
            continue;
        }
        let model = v.pointer("/message/model").and_then(|m| m.as_str());
        if model == Some("<synthetic>") {
            continue;
        }
        if s.model.is_none() {
            s.model = model.filter(|m| !m.is_empty()).map(str::to_string);
        }
        if s.tokens.is_none() {
            if let Some(u) = v.pointer("/message/usage") {
                let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
                s.tokens = Some(
                    n("input_tokens")
                        + n("cache_read_input_tokens")
                        + n("cache_creation_input_tokens"),
                );
            }
        }
    }
    s
}

/// The model's real context window in tokens, where the id tells it
/// ([`MODEL_WINDOWS`], e.g. a `[1m]` suffix).
pub fn model_window(model: &str) -> Option<u64> {
    let m = model.trim().to_ascii_lowercase();
    MODEL_WINDOWS
        .iter()
        .find(|(suffix, _)| m.ends_with(suffix))
        .map(|(_, w)| *w)
}

/// Format a token count compactly: `950`, `42k`, `1.2M`.
pub fn fmt_tokens(t: u64) -> String {
    match t {
        0..=999 => t.to_string(),
        1_000..=999_999 => format!("{}k", (t + 500) / 1000),
        _ => {
            let m = t as f64 / 1e6;
            if (m - m.round()).abs() < 0.05 {
                format!("{}M", m.round())
            } else {
                format!("{m:.1}M")
            }
        }
    }
}

#[cfg(test)]
mod context_tests {
    use super::*;
    use serde_json::json;

    fn transcript(lines: &[serde_json::Value]) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.jsonl");
        let text: Vec<String> = lines.iter().map(|v| v.to_string()).collect();
        std::fs::write(&p, text.join("\n")).unwrap();
        (d, p)
    }

    fn asst(model: &str, input: u64, read: u64, create: u64) -> serde_json::Value {
        json!({"type":"assistant","message":{"model":model,"usage":{
            "input_tokens":input,"cache_read_input_tokens":read,
            "cache_creation_input_tokens":create,"output_tokens":900}}})
    }

    #[test]
    fn context_is_current_prompt_not_cumulative() {
        // Several turns: only the last turn's prompt counts, not their sum.
        let (_d, p) = transcript(&[
            asst("claude-opus-5-5", 2, 30_000, 1_000),
            json!({"type":"user","message":{"content":"x"}}),
            asst("claude-opus-5-5", 2, 40_000, 2_000),
            json!({"type":"user","message":{"content":"y"}}),
        ]);
        assert_eq!(claude_transcript_tokens(&p), Some(42_002));
        let f = claude_transcript_usage(&p, 200_000.0).unwrap();
        assert!((f - 0.21001).abs() < 1e-4, "{f}");
    }

    #[test]
    fn context_resets_after_compaction() {
        let (_d, p) = transcript(&[
            asst("claude-opus-5-5", 2, 180_000, 0),
            json!({"type":"system","subtype":"compact_boundary",
                   "compactMetadata":{"preTokens":180_002,"postTokens":13_612}}),
            json!({"type":"user","isCompactSummary":true,"message":{"content":"summary"}}),
        ]);
        assert_eq!(claude_transcript_tokens(&p), Some(13_612));
        // Without postTokens: 0, never the pre-compaction value.
        let (_d2, p2) = transcript(&[
            asst("claude-opus-5-5", 2, 180_000, 0),
            json!({"type":"system","subtype":"compact_boundary"}),
        ]);
        assert_eq!(claude_transcript_tokens(&p2), Some(0));
        // The first turn after compaction is read again.
        let (_d3, p3) = transcript(&[
            asst("claude-opus-5-5", 2, 180_000, 0),
            json!({"type":"system","subtype":"compact_boundary",
                   "compactMetadata":{"postTokens":13_612}}),
            asst("claude-opus-5-5", 2, 15_000, 500),
        ]);
        assert_eq!(claude_transcript_tokens(&p3), Some(15_502));
    }

    #[test]
    fn context_of_new_session_is_zero() {
        // Fresh restart or /clear: a new transcript with no assistant turn yet
        // reports 0 so the old session's value is overwritten.
        let (_d, p) = transcript(&[json!({"type":"user","message":{"content":"hi"}})]);
        assert_eq!(claude_transcript_tokens(&p), Some(0));
        assert_eq!(
            claude_transcript_tokens(Path::new("/nonexistent/t.jsonl")),
            None
        );
    }

    #[test]
    fn context_skips_sidechain_and_synthetic() {
        let mut side = asst("claude-haiku-5-5", 2, 150_000, 0);
        side["isSidechain"] = json!(true);
        let (_d, p) = transcript(&[
            asst("claude-opus-5-5", 2, 20_000, 0),
            side,
            asst("<synthetic>", 0, 0, 0),
        ]);
        assert_eq!(claude_transcript_tokens(&p), Some(20_002));
    }

    #[test]
    fn context_budget_sources_explicit_first() {
        // Nothing set: no explicit budget, the 200k default project-wide.
        assert_eq!(budget_from(None, None), DEFAULT_CONTEXT_BUDGET);
        assert_eq!(explicit_from(None, None), None);
        assert_eq!(budget_from(Some("1000000"), None), 1_000_000.0);
        assert_eq!(budget_from(Some("0"), None), DEFAULT_CONTEXT_BUDGET);
        assert_eq!(
            explicit_from(
                None,
                Some("  context_budget: 1\ncontext_budget: '400000'\n")
            ),
            Some(400_000)
        );
    }

    #[test]
    fn rule1_explicit_budget_wins_and_may_be_exceeded() {
        let b = resolve_budget(
            Some(300_000),
            Some(1_000_000),
            Some("opus[1m]"),
            Some(600_000),
        );
        assert_eq!(
            b,
            Budget {
                tokens: 300_000,
                explicit: true
            }
        );
        // Only an explicit budget reports more than 100 %.
        assert!((b.used(600_000) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn rule2_reported_window_beats_the_model_table() {
        let b = resolve_budget(None, Some(500_000), Some("opus[1m]"), Some(10_000));
        assert_eq!(
            b,
            Budget {
                tokens: 500_000,
                explicit: false
            }
        );
        let raw = json!({"context_window": {"context_window_size": 1_000_000}});
        assert_eq!(reported_window(&raw), Some(1_000_000));
        assert_eq!(
            reported_window(&json!({"context_window_size": 200_000})),
            Some(200_000)
        );
        assert_eq!(reported_window(&json!({"context_window": 0})), None);
        assert_eq!(reported_window(&json!({})), None);
    }

    #[test]
    fn rule3_model_id_tells_the_window() {
        assert_eq!(model_window("opus[1m]"), Some(1_000_000));
        assert_eq!(model_window("claude-sonnet-5-5[1M]"), Some(1_000_000));
        assert_eq!(model_window("claude-opus-5-5"), None);
        let b = resolve_budget(None, None, Some("opus[1m]"), Some(150_000));
        assert_eq!(b.tokens, 1_000_000);
        // 150k on a 1M model is 15 %, not 75 %: no early fresh restart.
        assert!((b.used(150_000) - 0.15).abs() < 1e-6);
    }

    #[test]
    fn rule4_observed_prompt_steps_the_window_up() {
        // The report: 252k tokens on a 200k default budget showed 1.26.
        let b = resolve_budget(None, None, Some("claude-opus-5-5"), Some(252_000));
        assert_eq!(
            b,
            Budget {
                tokens: 1_000_000,
                explicit: false
            }
        );
        assert!((b.used(252_000) - 0.252).abs() < 1e-6);
        // Past the largest known window: the observed size, never > 100 %.
        let b = resolve_budget(None, None, None, Some(1_500_000));
        assert_eq!(b.tokens, 1_500_000);
        assert_eq!(b.used(1_500_000), 1.0);
        // A reported window is stepped past too when outgrown.
        assert_eq!(
            resolve_budget(None, Some(200_000), None, Some(200_001)).tokens,
            1_000_000
        );
    }

    #[test]
    fn rule5_default_is_200k() {
        let b = resolve_budget(None, None, None, None);
        assert_eq!(
            b,
            Budget {
                tokens: 200_000,
                explicit: false
            }
        );
        let b = resolve_budget(None, None, Some("claude-opus-5-5"), Some(171_667));
        assert_eq!(b.tokens, 200_000);
        assert!((b.used(171_667) - 0.858335).abs() < 1e-4);
    }

    fn hook_input(raw: serde_json::Value) -> HookInput {
        serde_json::from_value(json!({"kind": "claude", "event": "post_tool", "raw": raw}))
            .expect("hook input")
    }

    #[test]
    fn context_report_keeps_the_stepped_up_window() {
        if std::env::var("JG_CONTEXT_WINDOW").is_ok() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        // A team file without context_budget: the global one is not read.
        std::fs::write(root.path().join("jonggrang.yaml"), "max_agents: 2\n").unwrap();
        let (_d, p) = transcript(&[asst("claude-opus-5-5", 2, 250_000, 0)]);
        let input = hook_input(json!({"transcript_path": p}));
        let used = context_report(&input, root.path(), Some("a7"), None).unwrap();
        assert!((used - 0.250002).abs() < 1e-4, "{used}");
        let (t, b) = agent_context(root.path(), "a7", None).unwrap();
        assert_eq!((t, b.tokens), (250_002, 1_000_000));
        // After a compaction the window stays 1M: 20k is 2 %, not 10 %.
        let (_d2, p2) = transcript(&[asst("claude-opus-5-5", 2, 20_000, 0)]);
        let input = hook_input(json!({"transcript_path": p2}));
        let used = context_report(&input, root.path(), Some("a7"), None).unwrap();
        assert!((used - 0.020002).abs() < 1e-4, "{used}");
        // Another model starts over from its own window.
        let (_d3, p3) = transcript(&[asst("claude-haiku-5-5", 2, 20_000, 0)]);
        let input = hook_input(json!({"transcript_path": p3}));
        let used = context_report(&input, root.path(), Some("a7"), None).unwrap();
        assert!((used - 0.10001).abs() < 1e-4, "{used}");
        // A launch model with [1m] sizes it before any overflow (the
        // transcript's plain id of the same family keeps it).
        let (_d4, p4) = transcript(&[asst("claude-opus-5-5", 2, 20_000, 0)]);
        let input = hook_input(json!({"transcript_path": p4}));
        let used = context_report(&input, root.path(), Some("a8"), Some("opus[1m]")).unwrap();
        assert!((used - 0.020002).abs() < 1e-4, "{used}");
        assert_eq!(
            agent_budget(root.path(), "a8", Some("opus[1m]")).tokens,
            1_000_000
        );
        assert_eq!(agent_budget(root.path(), "nobody", None).tokens, 200_000);
        // Pi's own fraction passes through untouched.
        let pi = hook_input(json!({"context_used": 0.4}));
        assert_eq!(
            context_report(&pi, root.path(), Some("a9"), None),
            Some(0.4)
        );
    }

    #[test]
    fn context_state_ignores_unsafe_agent_ids() {
        let root = tempfile::tempdir().unwrap();
        let st = ContextState {
            tokens: 1,
            peak: 1,
            ..Default::default()
        };
        st.save(root.path(), "../x");
        assert_eq!(ContextState::load(root.path(), "../x"), None);
        st.save(root.path(), "a1");
        assert_eq!(ContextState::load(root.path(), "a1"), Some(st));
    }

    #[test]
    fn context_budget_reads_project_team_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("jonggrang.yaml"), "context_budget: 300000\n").unwrap();
        if std::env::var("JG_CONTEXT_WINDOW").is_err() {
            assert_eq!(context_budget(d.path()), 300_000.0);
        }
    }

    #[test]
    fn claude_session_id_is_the_transcript_stem() {
        assert_eq!(
            claude_session_id("/h/.claude/projects/-x/0b1e2f3a-4c5d-6e7f-8a9b-0c1d2e3f4a5b.jsonl")
                .as_deref(),
            Some("0b1e2f3a-4c5d-6e7f-8a9b-0c1d2e3f4a5b")
        );
        assert_eq!(claude_session_id("/x/session.jsonl"), None);
        assert_eq!(claude_session_id("/x/0b1e2f3a.json"), None);
        assert_eq!(claude_session_id("/x/--continue.jsonl"), None);
    }

    #[test]
    fn live_model_follows_a_model_switch_mid_session() {
        if std::env::var("JG_CONTEXT_WINDOW").is_ok() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("jonggrang.yaml"), "max_agents: 2\n").unwrap();
        // Launched as haiku; a later turn runs on a [1m] opus after /model.
        let (_d, p) = transcript(&[
            asst("claude-haiku-5-5", 2, 30_000, 0),
            json!({"type":"user","message":{"content":"/model opus[1m]"}}),
        ]);
        let input = hook_input(json!({"transcript_path": p}));
        context_report(&input, root.path(), Some("a1"), Some("haiku")).unwrap();
        let st = ContextState::load(root.path(), "a1").unwrap();
        assert_eq!(st.live_model.as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(
            agent_budget(root.path(), "a1", Some("haiku")).tokens,
            200_000
        );
        // Append the new turn: only the appended bytes are read.
        let before = std::fs::metadata(&p).unwrap().len();
        assert_eq!(st.offset, Some(before));
        let mut text = std::fs::read_to_string(&p).unwrap();
        text.push('\n');
        text.push_str(&asst("claude-opus-5-5[1m]", 2, 40_000, 0).to_string());
        text.push('\n');
        std::fs::write(&p, text).unwrap();
        let used = context_report(&input, root.path(), Some("a1"), Some("haiku")).unwrap();
        assert!((used - 0.040002).abs() < 1e-4, "{used}");
        let st = ContextState::load(root.path(), "a1").unwrap();
        assert_eq!(st.live_model.as_deref(), Some("claude-opus-5-5[1m]"));
        assert_eq!(st.offset, Some(std::fs::metadata(&p).unwrap().len()));
        assert_eq!(
            agent_budget(root.path(), "a1", Some("haiku")).tokens,
            1_000_000
        );
        // A hook with nothing appended keeps the live model and tokens.
        let used = context_report(&input, root.path(), Some("a1"), Some("haiku")).unwrap();
        assert!((used - 0.040002).abs() < 1e-4, "{used}");
        // A compaction keeps the live model (the model did not change).
        let mut text = std::fs::read_to_string(&p).unwrap();
        text.push_str(
            &json!({"type":"system","subtype":"compact_boundary",
                    "compactMetadata":{"postTokens":5_000}})
            .to_string(),
        );
        text.push('\n');
        std::fs::write(&p, text).unwrap();
        context_report(&input, root.path(), Some("a1"), Some("haiku")).unwrap();
        let st = ContextState::load(root.path(), "a1").unwrap();
        assert_eq!(st.tokens, 5_000);
        assert_eq!(st.live_model.as_deref(), Some("claude-opus-5-5[1m]"));
        // A payload that names the model wins over the transcript.
        let named = hook_input(json!({"transcript_path": p, "model": {"id": "claude-sonnet-5-5"}}));
        context_report(&named, root.path(), Some("a1"), Some("haiku")).unwrap();
        let st = ContextState::load(root.path(), "a1").unwrap();
        assert_eq!(st.live_model.as_deref(), Some("claude-sonnet-5-5"));
    }

    #[test]
    fn transcript_model_survives_compaction_and_partial_lines() {
        let (_d, p) = transcript(&[
            asst("claude-opus-5-5", 2, 180_000, 0),
            json!({"type":"system","subtype":"compact_boundary",
                   "compactMetadata":{"postTokens":13_612}}),
        ]);
        assert_eq!(
            claude_transcript_context(&p),
            Some((13_612, Some("claude-opus-5-5".into())))
        );
        // A half-written last line is not read, nor counted in the offset.
        let mut text = std::fs::read_to_string(&p).unwrap();
        text.push('\n');
        let done = text.len() as u64;
        text.push_str("{\"type\":\"assistant\",\"message\":{\"model\":\"claude-hai");
        std::fs::write(&p, text).unwrap();
        let r = read_transcript(&p, None).unwrap();
        assert_eq!(r.offset, done);
        assert_eq!(r.model.as_deref(), Some("claude-opus-5-5"));
    }

    #[test]
    fn effective_model_prefers_the_live_one() {
        assert_eq!(effective_model(Some("haiku"), None), Some("haiku"));
        assert_eq!(
            effective_model(None, Some("claude-opus-5-5")),
            Some("claude-opus-5-5")
        );
        // Another family: the live model.
        assert_eq!(
            effective_model(Some("haiku"), Some("claude-opus-5-5")),
            Some("claude-opus-5-5")
        );
        // Same family, no window in the live id: the launch alias keeps [1m].
        assert_eq!(
            effective_model(Some("opus[1m]"), Some("claude-opus-5-5")),
            Some("opus[1m]")
        );
        // The live id tells its window: it wins.
        assert_eq!(
            effective_model(Some("opus"), Some("claude-opus-5-5[1m]")),
            Some("claude-opus-5-5[1m]")
        );
        // Unknown families: compared without the window suffix.
        assert_eq!(
            effective_model(Some("x-1[1m]"), Some("x-1")),
            Some("x-1[1m]")
        );
        assert_eq!(effective_model(Some("x-1"), Some("y-2")), Some("y-2"));
    }

    #[test]
    fn context_tokens_format() {
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_tokens(42_002), "42k");
        assert_eq!(fmt_tokens(200_000), "200k");
        assert_eq!(fmt_tokens(1_000_000), "1M");
        assert_eq!(fmt_tokens(1_250_000), "1.2M");
    }
}

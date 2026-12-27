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

/// Default context budget (tokens) that context percentages are relative to:
/// the agents' safe working limit, even on models whose real window is bigger.
pub const DEFAULT_CONTEXT_BUDGET: f32 = 200_000.0;
/// Only the transcript tail is scanned.
const TAIL_BYTES: u64 = 512 * 1024;

/// Fraction of the context budget in use, if the payload lets us know.
/// Pi: `context_used` (0..1). Claude: current prompt tokens from the
/// transcript ([`claude_transcript_tokens`]) over [`context_budget`].
pub fn context_used(input: &HookInput, root: &Path) -> Option<f32> {
    if let Some(c) = input.raw.get("context_used").and_then(|v| v.as_f64()) {
        return Some(c as f32);
    }
    let path = input.raw.get("transcript_path")?.as_str()?;
    claude_transcript_usage(Path::new(path), context_budget(root))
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

/// The context budget in tokens: `JG_CONTEXT_WINDOW` if set, else
/// `context_budget:` of the running team's config (`.jonggrang/runtime.json`
/// `team_config`, else `<root>/jonggrang.yaml`, else the global one), else
/// [`DEFAULT_CONTEXT_BUDGET`].
pub fn context_budget(root: &Path) -> f32 {
    let env = std::env::var("JG_CONTEXT_WINDOW").ok();
    let team = team_config_path(root).and_then(|p| std::fs::read_to_string(p).ok());
    budget_from(env.as_deref(), team.as_deref())
}

/// [`context_budget`] from its sources: the env value, then the team file text.
pub fn budget_from(env: Option<&str>, team_yaml: Option<&str>) -> f32 {
    let parse = |v: &str| v.trim().parse::<f32>().ok().filter(|w| *w > 0.0);
    if let Some(w) = env.and_then(parse) {
        return w;
    }
    team_yaml
        .and_then(|src| {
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
        .unwrap_or(DEFAULT_CONTEXT_BUDGET)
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
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let whole = len <= TAIL_BYTES;
    if !whole {
        f.seek(SeekFrom::Start(len - TAIL_BYTES)).ok()?;
    }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines().rev() {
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
            return Some(
                v.pointer("/compactMetadata/postTokens")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0),
            );
        }
        if ty != Some("assistant") {
            continue;
        }
        if v.pointer("/message/model").and_then(|m| m.as_str()) == Some("<synthetic>") {
            continue;
        }
        let Some(u) = v.pointer("/message/usage") else {
            continue;
        };
        let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        return Some(
            n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens"),
        );
    }
    whole.then_some(0)
}

/// The model's real context window in tokens, where the id tells it (a
/// `[1m]` suffix). Extra information only: percentages use the budget.
pub fn model_window(model: &str) -> Option<u64> {
    model
        .to_ascii_lowercase()
        .ends_with("[1m]")
        .then_some(1_000_000)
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
    fn context_budget_is_200k_not_model_window() {
        // An opus-5-class model at 171,667 tokens: 86% of the 200k safe
        // budget, whatever its real window; the override and team file win.
        let (_d, p) = transcript(&[asst("claude-opus-5-5", 1, 170_000, 1_666)]);
        let f = claude_transcript_usage(&p, budget_from(None, None)).unwrap();
        assert!((f - 0.858335).abs() < 1e-4, "{f}");
        assert_eq!(budget_from(Some("1000000"), None), 1_000_000.0);
        assert_eq!(budget_from(Some("0"), None), DEFAULT_CONTEXT_BUDGET);
        assert_eq!(
            budget_from(
                None,
                Some("  context_budget: 1\ncontext_budget: '400000'\n")
            ),
            400_000.0
        );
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
    fn context_tokens_format() {
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_tokens(42_002), "42k");
        assert_eq!(fmt_tokens(200_000), "200k");
        assert_eq!(fmt_tokens(1_000_000), "1M");
        assert_eq!(fmt_tokens(1_250_000), "1.2M");
    }
}

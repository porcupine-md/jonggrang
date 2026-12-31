//! The harness session an agent's hook payload names, for automatic resume
//! (docs/teams.md "Automatic resume"). Recorded per agent in the ledger on
//! every heartbeat; jonggrang resumes only that exact session, never a
//! folder-wide "continue the newest".
//!
//! | harness | from the payload | resumed with |
//! |---|---|---|
//! | claude | `session_id`, else the transcript's stem | `--resume <id>` |
//! | codex | `session_id` | `resume <id>` |
//! | opencode | `session_id` | `--session <id>` |
//! | pi | `session_file` (its session JSONL) | `--session <path>` |
use jg_proto::{AgentSession, HookInput};
use serde_json::Value;
use std::path::Path;

/// The harnesses whose sessions jonggrang can resume.
pub const RESUMABLE: &[&str] = &["claude", "codex", "opencode", "pi"];

/// A session id safe to pass as one argv word: letters, digits, `-`, `_`,
/// at most 128 characters, never starting with `-` (no flag injection).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A session file path safe to resume: absolute, a `.jsonl` file, no
/// control characters.
pub fn valid_path(p: &str) -> bool {
    let path = Path::new(p);
    path.is_absolute()
        && p.len() <= 4096
        && !p.chars().any(char::is_control)
        && path.extension().is_some_and(|e| e == "jsonl")
}

fn id(kind: &str, value: String, root: &Path) -> Option<AgentSession> {
    valid_id(&value).then(|| AgentSession {
        harness: kind.into(),
        kind: "id".into(),
        value,
        root: root.display().to_string(),
    })
}

/// The session `input` (a `kind` hook payload) names, for project `root`.
pub fn session_ref(kind: &str, input: &HookInput, root: &Path) -> Option<AgentSession> {
    let raw = |k: &str| {
        input
            .raw
            .get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    match kind {
        "claude" => {
            let v = input
                .session_id
                .clone()
                .filter(|s| valid_id(s))
                .or_else(|| raw("transcript_path").and_then(|t| crate::claude_session_id(&t)))?;
            id(kind, v, root)
        }
        "codex" | "opencode" => id(kind, input.session_id.clone()?, root),
        "pi" => {
            let f = raw("session_file")?;
            valid_path(&f).then(|| AgentSession {
                harness: kind.into(),
                kind: "path".into(),
                value: f,
                root: root.display().to_string(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jg_proto::HookEvent;

    fn input(kind: &str, raw: Value) -> HookInput {
        crate::normalize::normalize(kind, HookEvent::PostTool, &raw.to_string()).unwrap()
    }

    #[test]
    fn session_ref_per_harness() {
        let root = Path::new("/p");
        let c = input(
            "claude",
            serde_json::json!({"session_id": "0b1e2f3a-4c5d", "transcript_path": "/x/y.jsonl"}),
        );
        assert_eq!(
            session_ref("claude", &c, root).unwrap().value,
            "0b1e2f3a-4c5d"
        );
        let c = input(
            "claude",
            serde_json::json!({"transcript_path": "/h/.claude/projects/-p/abc-123.jsonl"}),
        );
        assert_eq!(session_ref("claude", &c, root).unwrap().value, "abc-123");
        let x = input("codex", serde_json::json!({"session_id": "019a-77"}));
        let r = session_ref("codex", &x, root).unwrap();
        assert_eq!(
            (r.kind.as_str(), r.value.as_str(), r.root.as_str()),
            ("id", "019a-77", "/p")
        );
        let x = input("codex", serde_json::json!({"session_id": "--last"}));
        assert_eq!(session_ref("codex", &x, root), None);
        let o = input("opencode", serde_json::json!({"session_id": "ses_9Ab"}));
        assert_eq!(session_ref("opencode", &o, root).unwrap().value, "ses_9Ab");
        let p = input(
            "pi",
            serde_json::json!({"session_file": "/h/.pi/s/a.jsonl"}),
        );
        let r = session_ref("pi", &p, root).unwrap();
        assert_eq!(
            (r.kind.as_str(), r.value.as_str()),
            ("path", "/h/.pi/s/a.jsonl")
        );
        let p = input("pi", serde_json::json!({"session_file": "rel.jsonl"}));
        assert_eq!(session_ref("pi", &p, root), None);
        let g = input("gemini", serde_json::json!({"session_id": "abc"}));
        assert_eq!(session_ref("gemini", &g, root), None);
    }

    #[test]
    fn ids_and_paths_are_argv_safe() {
        assert!(valid_id("ses_01-AB"));
        assert!(!valid_id("-c"));
        assert!(!valid_id("a b"));
        assert!(!valid_id("a;rm"));
        assert!(valid_path("/a/b.jsonl"));
        assert!(!valid_path("/a/b.json"));
        assert!(!valid_path("/a/\nb.jsonl"));
    }
}

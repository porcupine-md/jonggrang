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

/// Claude's context window used for the estimate.
pub const CLAUDE_CONTEXT_TOKENS: f32 = 200_000.0;
/// Only the transcript tail is scanned.
const TAIL_BYTES: u64 = 512 * 1024;

/// Fraction of the context window in use, if the payload lets us know.
/// Pi: `context_used` (0..1). Claude: last assistant `message.usage` in the
/// transcript JSONL. Errors yield None.
pub fn context_used(input: &HookInput) -> Option<f32> {
    if let Some(c) = input.raw.get("context_used").and_then(|v| v.as_f64()) {
        return Some(c as f32);
    }
    let path = input.raw.get("transcript_path")?.as_str()?;
    claude_transcript_usage(Path::new(path))
}

pub fn claude_transcript_usage(path: &Path) -> Option<f32> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len > TAIL_BYTES {
        f.seek(SeekFrom::Start(len - TAIL_BYTES)).ok()?;
    }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines().rev() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) != Some("assistant") {
            continue;
        }
        let Some(u) = v.pointer("/message/usage") else {
            continue;
        };
        let n = |k: &str| u.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
        let tokens =
            n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
        return Some(tokens as f32 / CLAUDE_CONTEXT_TOKENS);
    }
    None
}

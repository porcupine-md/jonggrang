//! Shared hook-install IO. Per-harness wiring lives in [`crate::harness`].
use jg_proto::{Error, Result};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub use crate::harness::{claude_command, pi_extension_source, PI_EXTENSION_TS};

/// This binary, canonicalized.
pub fn self_bin() -> Result<PathBuf> {
    let exe = std::env::current_exe()
        .map_err(|e| Error::Other(format!("locate jonggrang binary: {e}")))?;
    Ok(exe.canonicalize().unwrap_or(exe))
}

/// What hooks, `.mcp.json`, the Pi extension and agent prompts call: the bare
/// command `jonggrang` when it resolves on PATH to this very binary (so
/// configs survive a reinstall and read cleanly), else its absolute path.
pub fn hook_bin() -> Result<PathBuf> {
    let me = self_bin()?;
    Ok(bare_if_on_path(&me, on_path("jonggrang").as_deref()))
}

/// The first `cmd` on PATH.
pub fn on_path(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(cmd))
        .find(|p| p.is_file())
}

/// `jonggrang` when `on_path` canonicalizes to `me`, else `me`.
pub fn bare_if_on_path(me: &Path, on_path: Option<&Path>) -> PathBuf {
    let same = on_path
        .and_then(|p| p.canonicalize().ok())
        .is_some_and(|p| p == me);
    if same {
        PathBuf::from("jonggrang")
    } else {
        me.to_path_buf()
    }
}

/// The binary as a shell word: bare, or double-quoted when it has spaces.
pub fn shell_word(bin: &Path) -> String {
    let b = bin.display().to_string();
    if b.contains(char::is_whitespace) {
        format!("\"{b}\"")
    } else {
        b
    }
}

/// The command an agent runs to read the jonggrang skill, e.g.
/// `jonggrang skill`. Falls back to the bare name.
pub fn skill_command() -> String {
    let bin = hook_bin().unwrap_or_else(|_| PathBuf::from("jonggrang"));
    format!("{} skill", shell_word(&bin))
}

pub(crate) fn io(e: std::io::Error, p: &Path) -> Error {
    Error::Other(format!("{}: {e}", p.display()))
}

pub(crate) fn read_json(p: &Path) -> Result<Map<String, Value>> {
    match std::fs::read_to_string(p) {
        Ok(s) if s.trim().is_empty() => Ok(Map::new()),
        Ok(s) => match serde_json::from_str::<Value>(&s) {
            Ok(Value::Object(m)) => Ok(m),
            Ok(_) => Err(Error::Invalid(format!(
                "{}: not a JSON object",
                p.display()
            ))),
            Err(e) => Err(Error::Invalid(format!("{}: {e}", p.display()))),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(io(e, p)),
    }
}

pub(crate) fn write(p: &Path, s: &str) -> Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| io(e, d))?;
    }
    std::fs::write(p, s).map_err(|e| io(e, p))
}

pub(crate) fn write_json(p: &Path, m: Map<String, Value>) -> Result<()> {
    let s =
        serde_json::to_string_pretty(&Value::Object(m)).map_err(|e| Error::Other(e.to_string()))?;
    write(p, &(s + "\n"))
}

pub(crate) fn obj<'a>(m: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let v = m.entry(key.to_string()).or_insert_with(|| json!({}));
    if !v.is_object() {
        *v = json!({});
    }
    v.as_object_mut().expect("object")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::skill_permission;

    #[test]
    fn claude_command_bare_or_quoted() {
        assert_eq!(
            claude_command(Path::new("jonggrang"), "stop"),
            "jonggrang hook stop --agent claude"
        );
        assert_eq!(
            claude_command(Path::new("/opt/my tools/jonggrang"), "stop"),
            "\"/opt/my tools/jonggrang\" hook stop --agent claude"
        );
        assert_eq!(
            skill_permission(Path::new("jonggrang")),
            "Bash(jonggrang skill:*)"
        );
        assert!(pi_extension_source(Path::new("jonggrang"))
            .contains("const BIN: string = \"jonggrang\";"));
    }

    #[test]
    fn bare_only_when_path_resolves_to_self() {
        let dir = tempfile::tempdir().unwrap();
        let me = dir.path().join("real/jonggrang");
        std::fs::create_dir_all(me.parent().unwrap()).unwrap();
        std::fs::write(&me, "").unwrap();
        let me = me.canonicalize().unwrap();
        let link = dir.path().join("jonggrang");
        std::os::unix::fs::symlink(&me, &link).unwrap();
        let other = dir.path().join("other");
        std::fs::write(&other, "").unwrap();
        assert_eq!(
            bare_if_on_path(&me, Some(&link)),
            PathBuf::from("jonggrang")
        );
        assert_eq!(bare_if_on_path(&me, Some(&other)), me);
        assert_eq!(bare_if_on_path(&me, None), me);
        assert_eq!(
            shell_word(Path::new("/a b/jonggrang")),
            "\"/a b/jonggrang\""
        );
    }
}

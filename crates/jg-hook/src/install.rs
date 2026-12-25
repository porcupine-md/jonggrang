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

/// Write `s` to `p` (parents created). Unchanged content is left alone;
/// otherwise a temp file next to it is renamed over it, so a reader (an
/// agent starting in another project that shares the file) never sees half
/// a file.
pub(crate) fn write(p: &Path, s: &str) -> Result<()> {
    if std::fs::read(p).is_ok_and(|cur| cur == s.as_bytes()) {
        return Ok(());
    }
    let d = p.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(d).map_err(|e| io(e, d))?;
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = d.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, s).map_err(|e| io(e, &tmp))?;
    std::fs::rename(&tmp, p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io(e, p)
    })
}

/// jonggrang's config directory: `$XDG_CONFIG_HOME/jonggrang`, else
/// `~/.config/jonggrang`. `None` without either variable.
pub fn config_home() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("jonggrang"))
}

// Migration helpers. Each one removes only jonggrang's entries and drops a
// container only when that removal emptied it: empty objects and arrays
// the user had stay as they were.

/// Remove the items `ours` matches from the array `doc[key]`; drop the key
/// when that emptied it. Returns whether anything was removed.
pub(crate) fn remove_items(
    doc: &mut Map<String, Value>,
    key: &str,
    ours: impl Fn(&Value) -> bool,
) -> bool {
    let Some(a) = doc.get_mut(key).and_then(Value::as_array_mut) else {
        return false;
    };
    let n = a.len();
    a.retain(|v| !ours(v));
    if a.len() == n {
        return false;
    }
    if a.is_empty() {
        doc.remove(key);
    }
    true
}

/// Run `f` on the object `doc[key]`; when `f` removed something (returns
/// true) and left the object empty, drop the key. Returns what `f` did.
pub(crate) fn in_object(
    doc: &mut Map<String, Value>,
    key: &str,
    f: impl FnOnce(&mut Map<String, Value>) -> bool,
) -> bool {
    let Some(o) = doc.get_mut(key).and_then(Value::as_object_mut) else {
        return false;
    };
    let changed = f(o);
    if changed && o.is_empty() {
        doc.remove(key);
    }
    changed
}

/// Remove hook handlers whose `command` `ours` matches from `doc.hooks`
/// (`{event: [{matcher?, hooks: [{command}]}]}`, Claude and Codex). Only a
/// group, event array or `hooks` object that removal emptied is dropped.
/// Returns whether anything was removed.
pub(crate) fn strip_hook_commands(
    doc: &mut Map<String, Value>,
    ours: impl Fn(&str) -> bool,
) -> bool {
    in_object(doc, "hooks", |hooks| {
        let mut any = false;
        hooks.retain(|_, v| {
            let Some(groups) = v.as_array_mut() else {
                return true;
            };
            let mut ev = false;
            groups.retain_mut(|g| {
                let Some(hs) = g.get_mut("hooks").and_then(Value::as_array_mut) else {
                    return true;
                };
                let n = hs.len();
                hs.retain(|h| !h.get("command").and_then(Value::as_str).is_some_and(&ours));
                if hs.len() == n {
                    return true;
                }
                ev = true;
                !hs.is_empty()
            });
            any |= ev;
            !(ev && groups.is_empty())
        });
        any
    })
}

/// Write `m` back to `p`, or delete `p` when nothing is left in it.
/// Returns whether the file changed.
pub(crate) fn rewrite_or_remove(
    p: &Path,
    before: &Map<String, Value>,
    m: Map<String, Value>,
) -> Result<bool> {
    if &m == before {
        return Ok(false);
    }
    if m.is_empty() {
        std::fs::remove_file(p).map_err(|e| io(e, p))?;
    } else {
        write_json(p, m)?;
    }
    Ok(true)
}

/// Remove `p` when its text starts with `header` (a file jonggrang
/// generated); a user file is left alone. Returns whether it was removed.
pub(crate) fn remove_if_ours(p: &Path, header: &str) -> Result<bool> {
    match std::fs::read_to_string(p) {
        Ok(s) if s.starts_with(header) => {
            std::fs::remove_file(p).map_err(|e| io(e, p))?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Remove `dir` and then its parents up to (not including) `stop`, each
/// only while empty.
pub(crate) fn remove_empty_dirs(dir: &Path, stop: &Path) {
    let mut d = dir.to_path_buf();
    while d.starts_with(stop) && d != stop {
        if std::fs::remove_dir(&d).is_err() {
            break;
        }
        match d.parent() {
            Some(p) => d = p.to_path_buf(),
            None => break,
        }
    }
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

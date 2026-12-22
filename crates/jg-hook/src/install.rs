//! Hook wiring for Claude Code and Pi.
use jg_proto::{Error, Result};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// The Pi extension source; `"__JONGGRANG_BIN__"` (with quotes) is replaced by
/// the binary path as a JSON/TS string literal.
pub const PI_EXTENSION_TS: &str = include_str!("../assets/pi-extension.ts");
const BIN_PLACEHOLDER: &str = "\"__JONGGRANG_BIN__\"";

/// (Claude event name, universal event, matcher)
const CLAUDE_EVENTS: &[(&str, &str, Option<&str>)] = &[
    ("PreToolUse", "pre_tool", Some("*")),
    ("PostToolUse", "post_tool", Some("*")),
    ("UserPromptSubmit", "prompt_submit", None),
    ("Stop", "stop", None),
    ("SessionStart", "session_start", None),
];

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

fn io(e: std::io::Error, p: &Path) -> Error {
    Error::Other(format!("{}: {e}", p.display()))
}

fn read_json(p: &Path) -> Result<Map<String, Value>> {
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

fn write(p: &Path, s: &str) -> Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| io(e, d))?;
    }
    std::fs::write(p, s).map_err(|e| io(e, p))
}

fn write_json(p: &Path, m: Map<String, Value>) -> Result<()> {
    let s =
        serde_json::to_string_pretty(&Value::Object(m)).map_err(|e| Error::Other(e.to_string()))?;
    write(p, &(s + "\n"))
}

fn obj<'a>(m: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let v = m.entry(key.to_string()).or_insert_with(|| json!({}));
    if !v.is_object() {
        *v = json!({});
    }
    v.as_object_mut().expect("object")
}

/// Shell command Claude runs for `event`. `bin` is an absolute path (quoted)
/// or the bare command `jonggrang` when that resolves to the same binary on
/// PATH (see `jonggrang init`).
pub fn claude_command(bin: &Path, event: &str) -> String {
    let b = bin.display().to_string();
    if bin.components().count() == 1 && !b.contains(char::is_whitespace) {
        format!("{b} hook {event} --agent claude")
    } else {
        format!("\"{b}\" hook {event} --agent claude")
    }
}

/// Claude permission rule that lets agents read the skill without a prompt
/// (matters with `jonggrang up --ask`).
pub fn skill_permission(bin: &Path) -> String {
    format!("Bash({} skill:*)", shell_word(bin))
}

fn is_ours(cmd: &str, bin: &str) -> bool {
    cmd.contains(" hook ") && (cmd.contains(bin) || cmd.contains("jonggrang"))
}

/// Remove previous jonggrang hook entries from one event's matcher groups.
fn strip_ours(groups: &mut Vec<Value>, bin: &str) {
    for g in groups.iter_mut() {
        if let Some(hooks) = g.get_mut("hooks").and_then(Value::as_array_mut) {
            hooks.retain(|h| {
                !h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| is_ours(c, bin))
            });
        }
    }
    groups.retain(|g| {
        g.get("hooks")
            .and_then(Value::as_array)
            .is_none_or(|h| !h.is_empty())
    });
}

fn install_claude(root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    let bin_s = bin.display().to_string();
    let settings_p = root.join(".claude").join("settings.json");
    let mut settings = read_json(&settings_p)?;
    {
        let hooks = obj(&mut settings, "hooks");
        // Drop stale jonggrang entries under any event, then add ours.
        for (_, v) in hooks.iter_mut() {
            if let Some(groups) = v.as_array_mut() {
                strip_ours(groups, &bin_s);
            }
        }
        hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
        for (name, event, matcher) in CLAUDE_EVENTS {
            let mut group = Map::new();
            if let Some(m) = matcher {
                group.insert("matcher".into(), json!(m));
            }
            group.insert(
                "hooks".into(),
                json!([{ "type": "command", "command": claude_command(bin, event) }]),
            );
            let v = hooks.entry(name.to_string()).or_insert_with(|| json!([]));
            if !v.is_array() {
                *v = json!([]);
            }
            v.as_array_mut().expect("array").push(Value::Object(group));
        }
    }
    {
        // `jonggrang skill` is read-only: never ask before running it. Rules
        // for another binary path (an older init) are replaced.
        let allow = obj(&mut settings, "permissions")
            .entry("allow")
            .or_insert_with(|| json!([]));
        if !allow.is_array() {
            *allow = json!([]);
        }
        let arr = allow.as_array_mut().expect("array");
        let rule = skill_permission(bin);
        arr.retain(|v| {
            v.as_str().is_none_or(|s| {
                s == rule
                    || !(s.starts_with("Bash(")
                        && s.ends_with(" skill:*)")
                        && s.contains("jonggrang"))
            })
        });
        if !arr.iter().any(|v| v == rule.as_str()) {
            arr.push(json!(rule));
        }
    }
    let enabled = settings
        .entry("enabledMcpjsonServers")
        .or_insert_with(|| json!([]));
    if !enabled.is_array() {
        *enabled = json!([]);
    }
    let arr = enabled.as_array_mut().expect("array");
    if !arr.iter().any(|v| v == "jonggrang") {
        arr.push(json!("jonggrang"));
    }
    write_json(&settings_p, settings)?;

    let mcp_p = root.join(".mcp.json");
    let mut mcp = read_json(&mcp_p)?;
    obj(&mut mcp, "mcpServers").insert(
        "jonggrang".into(),
        json!({ "command": bin_s, "args": ["mcp"] }),
    );
    write_json(&mcp_p, mcp)?;
    Ok(vec![settings_p, mcp_p])
}

/// The Pi extension with the binary path filled in.
pub fn pi_extension_source(bin: &Path) -> String {
    let lit = serde_json::to_string(&bin.display().to_string()).expect("string");
    PI_EXTENSION_TS.replace(BIN_PLACEHOLDER, &lit)
}

fn install_pi(root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    // Pi auto-discovers project extensions from `.pi/extensions/*.ts` once the
    // project is trusted (`pi --approve` or the trust prompt).
    let p = root.join(".pi").join("extensions").join("jonggrang.ts");
    write(&p, &pi_extension_source(bin))?;
    Ok(vec![p])
}

/// See `jg_hook::install`.
pub fn install(kind: &str, root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    match kind {
        "claude" => install_claude(root, bin),
        "pi" => install_pi(root, bin),
        other => Err(Error::Invalid(format!("unknown agent kind: {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

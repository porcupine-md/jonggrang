//! `jonggrang machine mcp import --from claude`: the user's Claude Code MCP
//! servers (user scope: `mcpServers` in `~/.claude.json`, and in
//! `~/.claude/settings.json` when it has one), imported disabled.
use super::store::{sanitize_name, Entry, Registry, Scope, Transport};
use anyhow::Context;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One server found in a Claude config, or why it is skipped.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The name in the Claude config.
    pub original: String,
    /// Where it was read.
    pub source: PathBuf,
    /// The entry to add, or the reason it is skipped.
    pub entry: Result<Entry, String>,
}

/// The Claude Code files to read under `home`.
pub fn claude_files(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".claude.json"),
        home.join(".claude").join("settings.json"),
    ]
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| match x {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn map(v: Option<&Value>) -> BTreeMap<String, String> {
    v.and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .map(|(k, v)| {
                    let v = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    (k.clone(), v)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One Claude `mcpServers` value as a (disabled) entry.
pub fn convert(name: &str, v: &Value) -> Result<Entry, String> {
    let kind = v.get("type").and_then(Value::as_str);
    let transport = match (kind, v.get("command"), v.get("url")) {
        (None | Some("stdio"), Some(Value::String(cmd)), _) => Transport::Stdio {
            command: cmd.clone(),
            args: strings(v.get("args")),
            cwd: v.get("cwd").and_then(Value::as_str).map(String::from),
            env: map(v.get("env")),
        },
        (None | Some("http"), _, Some(Value::String(url))) => Transport::Http {
            url: url.clone(),
            headers: map(v.get("headers")),
        },
        (Some("sse"), _, _) => return Err("sse transport is not supported (use http)".into()),
        (Some(other), _, _) => return Err(format!("unknown transport {other:?}")),
        _ => return Err("neither a command nor a url".into()),
    };
    let new = sanitize_name(name);
    if new.is_empty() {
        return Err("its name has no usable characters".into());
    }
    Ok(Entry {
        name: new,
        enabled: false,
        confirm: false,
        tools: vec![],
        scope: Scope::everywhere(),
        transport,
    })
}

/// Every server in `files`, in order; names already in `reg` (or found
/// earlier) are skipped. A missing file is skipped silently.
pub fn scan(files: &[PathBuf], reg: &Registry) -> anyhow::Result<Vec<Found>> {
    let mut out: Vec<Found> = Vec::new();
    for f in files {
        let text = match std::fs::read_to_string(f) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("reading {}", f.display())),
        };
        let v: Value =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", f.display()))?;
        let Some(servers) = v.get("mcpServers").and_then(Value::as_object) else {
            continue;
        };
        for (name, spec) in servers {
            let mut entry = convert(name, spec);
            if let Ok(e) = &entry {
                if reg.get(&e.name).is_some() {
                    entry = Err(format!("{} is registered already", e.name));
                } else if out
                    .iter()
                    .any(|o| o.entry.as_ref().is_ok_and(|x| x.name == e.name))
                {
                    entry = Err(format!("{} was found earlier", e.name));
                }
            }
            out.push(Found {
                original: name.clone(),
                source: f.clone(),
                entry,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_servers_convert() {
        let e = convert(
            "GitHub",
            &json!({"type":"stdio","command":"npx","args":["-y","gh"],"env":{"T":"x"}}),
        )
        .unwrap();
        assert_eq!(e.name, "github");
        assert!(!e.enabled, "imported disabled");
        assert_eq!(e.transport.secret_keys(), ["T"]);
        let e = convert("w", &json!({"command":"srv"})).unwrap();
        assert_eq!(e.transport.kind(), "stdio");
        let e = convert(
            "web",
            &json!({"type":"http","url":"https://x/mcp","headers":{"A":"b"}}),
        )
        .unwrap();
        assert_eq!(e.transport.target(), "https://x/mcp");
        assert!(convert("s", &json!({"type":"sse","url":"u"})).is_err());
        assert!(convert("n", &json!({})).is_err());
        assert!(convert("__", &json!({"command":"x"})).is_err());
    }

    #[test]
    fn scan_reads_user_scope_and_skips_known_names() {
        let d = tempfile::tempdir().unwrap();
        let files = claude_files(d.path());
        std::fs::write(
            &files[0],
            r#"{"mcpServers":{"a":{"command":"x"},"b":{"url":"u"}},
               "projects":{"/p":{"mcpServers":{"proj":{"command":"y"}}}}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(files[1].parent().unwrap()).unwrap();
        std::fs::write(
            &files[1],
            r#"{"mcpServers":{"A":{"command":"z"},"c":{"command":"w"}}}"#,
        )
        .unwrap();
        let mut reg = Registry::default();
        reg.add(convert("b", &json!({"url":"u"})).unwrap(), false)
            .unwrap();
        let found = scan(&files, &reg).unwrap();
        let names: Vec<_> = found
            .iter()
            .map(|f| (f.original.as_str(), f.entry.is_ok()))
            .collect();
        assert_eq!(
            names,
            [("a", true), ("b", false), ("A", false), ("c", true)]
        );
        // A home without Claude files finds nothing.
        let empty = tempfile::tempdir().unwrap();
        assert!(scan(&claude_files(empty.path()), &reg).unwrap().is_empty());
    }
}

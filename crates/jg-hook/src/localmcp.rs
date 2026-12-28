//! Server-side guard for local MCP calls (docs/local-mcp.md, "Security").
//!
//! An attached user's machine forwards its local MCP servers to their
//! remote session; agents see them as `local-<name>` and call
//! `mcp__local-<name>__<tool>`. Before every such call this guard:
//! - refuses it when the session has no registration for `<name>`;
//! - refuses a tool outside the name's registered allowlist;
//! - lets the caller record a `localmcp.call` event with a short, redacted
//!   argument summary ([`summary`]).
//!
//! The registration is `jonggrang mcp-forward register`'s file
//! `<runtime dir>/sessions/<session>.json` (jg-cli `localmcp::forward`),
//! read here without jg-cli: names, allowlists and the private dir.
//!
//! Confirmation is not decided here: agents run as the server's OS user and
//! could bypass this hook (run `jonggrang mcp-proxy` from bash), so the
//! user's own machine holds and asks every call of a confirm entry (jg-cli
//! `localmcp::bridge` and `localmcp::confirm`). A call is asked exactly
//! once, there.
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Longest argument summary in an event or a confirm prompt.
pub const SUMMARY_CHARS: usize = 120;

/// The event recorded for every allowed local MCP call.
pub const CALL_EVENT: &str = "localmcp.call";

/// The private runtime dir for local MCP forwarding on this machine:
/// `$JG_LOCAL_MCP_DIR`, else `$XDG_RUNTIME_DIR/jonggrang/mcp`, else
/// `~/.local/state/jonggrang/mcp`.
pub fn runtime_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("JG_LOCAL_MCP_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d));
    }
    let xdg = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir());
    let base = match xdg {
        Some(x) => x,
        None => PathBuf::from(std::env::var_os("HOME").filter(|v| !v.is_empty())?)
            .join(".local")
            .join("state"),
    };
    Some(base.join("jonggrang").join("mcp"))
}

/// The candi session a project's agents run in: the one `up` recorded in
/// `.jonggrang/runtime.json`, else `default` (as agent launch picks it).
pub fn session_of(root: &Path) -> String {
    std::fs::read_to_string(root.join(".jonggrang").join("runtime.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("session")?.as_str().map(str::to_string))
        .unwrap_or_else(|| "default".to_string())
}

/// One session's registration, as the hook needs it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Registration {
    pub session: String,
    pub names: Vec<String>,
    #[serde(default)]
    pub tools: BTreeMap<String, Vec<String>>,
    /// The private dir (token and socket); `None` while detached.
    #[serde(default)]
    pub dir: Option<PathBuf>,
}

impl Registration {
    pub fn socket(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("s"))
    }

    /// The connection token, from its 0600 file.
    pub fn token(&self) -> Option<String> {
        let t = std::fs::read_to_string(self.dir.as_ref()?.join("token")).ok()?;
        let t = t.trim().to_string();
        (t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())).then_some(t)
    }
}
/// A session name usable as a file name (as `mcp-forward` checks it).
fn session_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The session's registration under `base`, if any.
pub fn load(base: &Path, session: &str) -> Option<Registration> {
    if !session_ok(session) {
        return None;
    }
    let path = base.join("sessions").join(format!("{session}.json"));
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// `(server name, tool)` of a local MCP tool call, from the harness's tool
/// name: `mcp__local-<name>__<tool>` (Claude Code, Codex and the other
/// `mcp__<server>__<tool>` harnesses), or `local-<name>__<tool>` /
/// `local-<name>.<tool>` for harnesses that drop the `mcp__` prefix, or
/// opencode's `local-<name>_<tool>` (server name, one `_`, tool). Server
/// names are `[a-z0-9-]`, so the first separator that leaves a valid name
/// ends it (`__`, then `.`, then, without `mcp__`, a single `_`).
///
/// Pi names them `mcp__local_<name>__<tool>`: every character other than
/// letters, digits and `_` becomes `_`, the `-` of the server name too, so
/// its `_` are read back as `-` (names never hold `_`). A name with `--`
/// is ambiguous here; [`check`] resolves Pi names against the registered
/// names first ([`pi_resolve`]).
pub fn parse_tool(name: &str) -> Option<(String, String)> {
    if let Some(rest) = name.strip_prefix(PI_PREFIX) {
        let (s, t) = rest.split_once("__")?;
        let ok = !s.is_empty()
            && !s.starts_with('_')
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        return (ok && !t.is_empty()).then(|| (s.replace('_', "-"), t.to_string()));
    }
    let (rest, seps): (&str, &[&str]) = match name.strip_prefix("mcp__local-") {
        Some(r) => (r, &["__", "."]),
        None => (name.strip_prefix("local-")?, &["__", ".", "_"]),
    };
    let valid = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    seps.iter()
        .filter_map(|sep| rest.split_once(sep))
        .find(|(s, t)| valid(s) && !t.is_empty())
        .map(|(s, t)| (s.to_string(), t.to_string()))
}

/// How Pi's tool names of a `local-<name>` server start.
const PI_PREFIX: &str = "mcp__local_";

/// Pi's form of a server or tool name: every character other than ASCII
/// letters, digits and `_` becomes `_`.
fn pi_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// `(server, tool)` of Pi tool name `name` for one of the registered
/// `names`: the longest name whose Pi form, then `__`, starts the rest, so
/// `a--b` (`mcp__local_a__b__x`) is not read as server `a`.
pub fn pi_resolve(name: &str, names: &[String]) -> Option<(String, String)> {
    let rest = name.strip_prefix(PI_PREFIX)?;
    names
        .iter()
        .filter_map(|n| {
            let t = rest.strip_prefix(&format!("{}__", pi_name(n)))?;
            (!t.is_empty()).then(|| (n.clone(), t.to_string()))
        })
        .max_by_key(|(n, _)| n.len())
}

const SECRET_WORDS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "credential",
    "api_key",
    "apikey",
    "private_key",
    "access_key",
    "authorization",
    "auth",
    "cookie",
    "session",
];

fn secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase().replace('-', "_");
    SECRET_WORDS.iter().any(|w| k.contains(w))
}

/// Values of secret-looking keys become `***`, at any depth.
fn mask(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| {
                    let v = if secret_key(k) && !v.is_null() {
                        json!("***")
                    } else {
                        mask(v)
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(mask).collect()),
        Value::String(s) if crate::security::looks_secret(s).is_some() => json!("***"),
        other => other.clone(),
    }
}

/// A short, sanitized summary of a call's arguments for the event log and
/// the confirm prompt: compact JSON, values of secret-looking keys masked,
/// secret shapes redacted ([`crate::security::redact`]), one line, at most
/// [`SUMMARY_CHARS`] characters.
pub fn summary(args: &Value) -> String {
    if args.is_null() || args.as_object().is_some_and(|m| m.is_empty()) {
        return String::new();
    }
    let text = mask(args).to_string();
    let text = crate::security::redact(&text).replace(['\n', '\r', '\t'], " ");
    if text.chars().count() <= SUMMARY_CHARS {
        return text;
    }
    let mut s: String = text.chars().take(SUMMARY_CHARS - 1).collect();
    s.push('…');
    s
}

/// The guard's verdict on one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Not a local MCP tool.
    NotLocal,
    Deny(String),
    /// Go; record it.
    Allow {
        server: String,
        tool: String,
        args: String,
    },
}

/// What the guard knows about the call besides its name and arguments.
pub struct Call<'a> {
    pub session: &'a str,
}

/// Check one call of `tool_name` with `args` against `reg` (the session's
/// registration).
pub fn check(tool_name: &str, args: &Value, reg: Option<&Registration>, call: &Call) -> Verdict {
    let Some(parsed) = parse_tool(tool_name) else {
        return Verdict::NotLocal;
    };
    let (server, tool) = reg
        .and_then(|r| pi_resolve(tool_name, &r.names))
        .unwrap_or(parsed);
    let Some(reg) = reg.filter(|r| r.names.contains(&server)) else {
        return Verdict::Deny(format!(
            "LOCAL MCP: no user has forwarded local MCP server `{server}` to session `{}`, so \
             `{tool_name}` is not available here. Only the user who registered it on their own \
             machine can make it available, by attaching with it enabled and in scope \
             (`jonggrang machine mcp`); do not retry this tool.",
            call.session
        ));
    };
    let allowed = reg.tools.get(&server).filter(|t| !t.is_empty());
    if let Some(allowed) = allowed {
        // opencode turns every character outside `[A-Za-z0-9_-]` of a tool
        // name into `_`, so `a.b` arrives as `a_b`. The bridge still checks
        // the real name opencode sends it.
        let opencode_name = |a: &String| -> String {
            a.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        };
        // Pi turns every character outside `[A-Za-z0-9_]` into `_`.
        if !allowed
            .iter()
            .any(|a| *a == tool || opencode_name(a) == tool || pi_name(a) == tool)
        {
            return Verdict::Deny(format!(
                "LOCAL MCP: tool `{tool}` of local MCP server `{server}` is not in its allowlist \
                 (allowed: {}). The user who registered it decides this on their machine \
                 (`jonggrang machine mcp tools {server}`); use an allowed tool or do without.",
                allowed.join(", ")
            ));
        }
    }
    let args = summary(args);
    Verdict::Allow { server, tool, args }
}

/// The event data recorded for an allowed call.
pub fn event_data(server: &str, tool: &str, args: &str) -> Value {
    json!({"server": format!("local-{server}"), "tool": tool, "args": args})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg(dir: Option<PathBuf>) -> Registration {
        Registration {
            session: "proj".into(),
            names: vec!["gh".into(), "chrome".into()],
            tools: [("gh".to_string(), vec!["echo".to_string()])].into(),
            dir,
        }
    }

    fn call() -> Call<'static> {
        Call { session: "proj" }
    }

    #[test]
    fn parses_harness_tool_names() {
        let p = |s| parse_tool(s);
        assert_eq!(p("mcp__local-gh__echo"), Some(("gh".into(), "echo".into())));
        assert_eq!(
            p("mcp__local-my-srv__a__b"),
            Some(("my-srv".into(), "a__b".into()))
        );
        assert_eq!(p("local-gh__echo"), Some(("gh".into(), "echo".into())));
        assert_eq!(p("local-gh.echo"), Some(("gh".into(), "echo".into())));
        assert_eq!(p("mcp__jonggrang__task_next"), None);
        assert_eq!(p("mcp__local-gh"), None);
        assert_eq!(p("mcp__local-GH__x"), None);
        assert_eq!(p("Bash"), None);
        // opencode: `<server>_<tool>`, the tool may hold `_` itself.
        assert_eq!(p("local-gh_echo"), Some(("gh".into(), "echo".into())));
        assert_eq!(
            p("local-my-srv_list_items"),
            Some(("my-srv".into(), "list_items".into()))
        );
        assert_eq!(
            p("local-gh_get__x"),
            Some(("gh".into(), "get__x".into())),
            "an invalid server before `__` falls through to `_`"
        );
        assert_eq!(p("local-gh_"), None);
        assert_eq!(p("local-_x"), None);
        assert_eq!(p("mcp__local-gh_echo"), None, "`_` only without mcp__");
    }

    #[test]
    fn opencode_calls_go_through_the_allowlist() {
        let r = reg(None);
        let args = json!({});
        assert!(matches!(
            check("local-gh_echo", &args, Some(&r), &call()),
            Verdict::Allow { .. }
        ));
        assert!(matches!(
            check("local-gh_delete_repo", &args, Some(&r), &call()),
            Verdict::Deny(_)
        ));
        assert!(matches!(
            check("local-docs_x", &args, Some(&r), &call()),
            Verdict::Deny(_)
        ));
        // An allowlisted `browser.open` reaches the hook as `browser_open`.
        let mut r = reg(None);
        r.tools.insert("chrome".into(), vec!["browser.open".into()]);
        assert!(matches!(
            check("local-chrome_browser_open", &args, Some(&r), &call()),
            Verdict::Allow { .. }
        ));
        assert!(matches!(
            check("local-chrome_browser_close", &args, Some(&r), &call()),
            Verdict::Deny(_)
        ));
    }

    #[test]
    fn parses_pi_tool_names() {
        let p = |s| parse_tool(s);
        assert_eq!(p("mcp__local_gh__echo"), Some(("gh".into(), "echo".into())));
        assert_eq!(
            p("mcp__local_my_srv__list_items"),
            Some(("my-srv".into(), "list_items".into()))
        );
        assert_eq!(p("mcp__local_gh__a__b"), Some(("gh".into(), "a__b".into())));
        assert_eq!(p("mcp__local_gh__"), None);
        assert_eq!(p("mcp__local__x__y"), None);
        assert_eq!(p("mcp__local_GH__x"), None);
        assert_eq!(p("mcp__local_gh"), None);
        let names = vec!["a".to_string(), "a--b".to_string(), "my-srv".to_string()];
        assert_eq!(
            pi_resolve("mcp__local_a__b__x", &names),
            Some(("a--b".into(), "x".into())),
            "the longest registered name wins"
        );
        assert_eq!(
            pi_resolve("mcp__local_a__x", &names),
            Some(("a".into(), "x".into()))
        );
        assert_eq!(
            pi_resolve("mcp__local_my_srv__go", &names),
            Some(("my-srv".into(), "go".into()))
        );
        assert_eq!(pi_resolve("mcp__local_zz__go", &names), None);
        assert_eq!(pi_resolve("mcp__local-a__x", &names), None);
    }

    #[test]
    fn pi_calls_go_through_the_allowlist() {
        let args = json!({"text": "hi"});
        let mut r = reg(None);
        r.names.push("a--b".into());
        r.tools.insert(
            "chrome".into(),
            vec!["browser.open".into(), "new-tab".into()],
        );
        assert_eq!(
            check("mcp__local_gh__echo", &args, Some(&r), &call()),
            Verdict::Allow {
                server: "gh".into(),
                tool: "echo".into(),
                args: r#"{"text":"hi"}"#.into(),
            }
        );
        assert!(matches!(
            check("mcp__local_gh__env", &args, Some(&r), &call()),
            Verdict::Deny(m) if m.contains("not in its allowlist")
        ));
        for ok in [
            "mcp__local_chrome__browser_open",
            "mcp__local_chrome__new_tab",
        ] {
            assert!(
                matches!(check(ok, &args, Some(&r), &call()), Verdict::Allow { .. }),
                "{ok}"
            );
        }
        assert!(matches!(
            check("mcp__local_chrome__close", &args, Some(&r), &call()),
            Verdict::Deny(_)
        ));
        assert!(matches!(
            check("mcp__local_a__b__x", &args, Some(&r), &call()),
            Verdict::Allow { server, tool, .. } if server == "a--b" && tool == "x"
        ));
        assert!(matches!(
            check("mcp__local_docs__x", &args, Some(&r), &call()),
            Verdict::Deny(m) if m.contains("`docs`")
        ));
        assert!(matches!(
            check("mcp__local_gh__echo", &args, None, &call()),
            Verdict::Deny(m) if m.contains("no user has forwarded")
        ));
    }

    #[test]
    fn missing_registration_and_unforwarded_names_are_denied() {
        let args = json!({});
        let v = check("mcp__local-gh__echo", &args, None, &call());
        assert!(
            matches!(&v, Verdict::Deny(r) if r.contains("no user has forwarded") && r.contains("`proj`")),
            "{v:?}"
        );
        let r = reg(None);
        let v = check("mcp__local-docs__x", &args, Some(&r), &call());
        assert!(
            matches!(&v, Verdict::Deny(r) if r.contains("`docs`")),
            "{v:?}"
        );
        assert_eq!(
            check("mcp__jonggrang__task_next", &args, Some(&r), &call()),
            Verdict::NotLocal
        );
    }

    #[test]
    fn allowlist_is_enforced() {
        let r = reg(None);
        let a = json!({"text": "hi"});
        assert_eq!(
            check("mcp__local-gh__echo", &a, Some(&r), &call()),
            Verdict::Allow {
                server: "gh".into(),
                tool: "echo".into(),
                args: r#"{"text":"hi"}"#.into(),
            }
        );
        let v = check("mcp__local-gh__env", &a, Some(&r), &call());
        assert!(
            matches!(&v, Verdict::Deny(r) if r.contains("not in its allowlist") && r.contains("allowed: echo")),
            "{v:?}"
        );
    }

    #[test]
    fn summary_is_short_and_redacted() {
        let s =
            summary(&json!({"url": "https://x", "api_key": "abc", "nested": {"Auth-Token": "zz"}}));
        assert!(s.contains("https://x"), "{s}");
        assert!(!s.contains("abc") && !s.contains("zz"), "{s}");
        assert!(s.contains("***"), "{s}");
        let s = summary(&json!({"text": "ghp_0123456789abcdefghijABCDEFGHIJ012345"}));
        assert!(!s.contains("ghp_0123456789abcdefghij"), "{s}");
        let s = summary(&json!({"text": "x".repeat(500)}));
        assert_eq!(s.chars().count(), SUMMARY_CHARS);
        assert!(s.ends_with('…'));
        assert_eq!(summary(&json!({})), "");
        assert_eq!(summary(&json!({"a": "1\n2"})), r#"{"a":"1\n2"}"#);
    }

    #[test]
    fn registration_loads_from_the_session_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sessions")).unwrap();
        std::fs::write(
            d.path().join("sessions/proj.json"),
            r#"{"session":"proj","names":["gh"],"tools":{"gh":["echo"]},"dir":null}"#,
        )
        .unwrap();
        let r = load(d.path(), "proj").unwrap();
        assert_eq!(r.names, ["gh"]);
        assert!(r.socket().is_none());
        assert!(load(d.path(), "../proj").is_none());
        assert!(load(d.path(), "other").is_none());
        let root = tempfile::tempdir().unwrap();
        assert_eq!(session_of(root.path()), "default");
        std::fs::create_dir_all(root.path().join(".jonggrang")).unwrap();
        std::fs::write(
            root.path().join(".jonggrang/runtime.json"),
            r#"{"session":"proj"}"#,
        )
        .unwrap();
        assert_eq!(session_of(root.path()), "proj");
    }
}

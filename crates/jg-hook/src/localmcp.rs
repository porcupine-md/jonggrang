//! Server-side guard for local MCP calls (docs/local-mcp.md, "Security").
//!
//! An attached user's machine forwards its local MCP servers to their
//! remote session; agents see them as `local-<name>` and call
//! `mcp__local-<name>__<tool>`. Before every such call this guard:
//! - refuses it when the session has no registration for `<name>`;
//! - refuses a tool outside the name's registered allowlist;
//! - for a name registered with confirm, asks the user on their own
//!   machine through the forwarded socket and waits up to
//!   [`CONFIRM_SECS`] (no answer: deny);
//! - lets the caller record a `localmcp.call` event with a short, redacted
//!   argument summary ([`summary`]).
//!
//! The registration is `jonggrang mcp-forward register`'s file
//! `<runtime dir>/sessions/<session>.json` (jg-cli `localmcp::forward`),
//! read here without jg-cli: names, allowlists, confirm names and the
//! private dir with the token and socket.
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a confirm waits for the user's answer.
pub const CONFIRM_SECS: u64 = 60;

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
    /// Names whose calls wait for the user's approval.
    #[serde(default)]
    pub confirm: Vec<String>,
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

    fn grants_file(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("grants"))
    }

    /// "Allow for this task" answers given during this attach.
    pub fn granted(&self, task: &str, name: &str, tool: &str) -> bool {
        let Some(f) = self.grants_file() else {
            return false;
        };
        let key = grant_key(task, name, tool);
        std::fs::read_to_string(f).is_ok_and(|t| t.lines().any(|l| l == key))
    }

    /// Remember an "allow for this task" answer (until the user detaches:
    /// the file lives in the attach's private dir).
    pub fn grant(&self, task: &str, name: &str, tool: &str) -> std::io::Result<()> {
        let Some(f) = self.grants_file() else {
            return Ok(());
        };
        let mut o = std::fs::OpenOptions::new();
        o.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        writeln!(o.open(f)?, "{}", grant_key(task, name, tool))
    }
}

fn grant_key(task: &str, name: &str, tool: &str) -> String {
    format!("{task}\t{name}\t{tool}")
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
/// `local-<name>.<tool>` for harnesses that drop the `mcp__` prefix.
/// Server names are `[a-z0-9-]`, so the first `__` (or `.`) ends it.
pub fn parse_tool(name: &str) -> Option<(String, String)> {
    let rest = name
        .strip_prefix("mcp__local-")
        .or_else(|| name.strip_prefix("local-"))?;
    let (server, tool) = rest
        .split_once("__")
        .or_else(|| rest.split_once('.'))
        .filter(|(s, t)| !s.is_empty() && !t.is_empty())?;
    server
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        .then(|| (server.to_string(), tool.to_string()))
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

/// What a user answered to a confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Allow this call.
    Once,
    /// Allow this tool for the rest of the agent's task.
    Task,
    Deny,
}

impl Answer {
    pub fn as_str(self) -> &'static str {
        match self {
            Answer::Once => "once",
            Answer::Task => "task",
            Answer::Deny => "deny",
        }
    }

    pub fn parse(s: &str) -> Answer {
        match s {
            "once" => Answer::Once,
            "task" => Answer::Task,
            _ => Answer::Deny,
        }
    }
}

/// What the user is asked: shown on their own machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmRequest {
    /// The agent's display name.
    pub agent: String,
    pub server: String,
    pub tool: String,
    /// [`summary`] of the arguments.
    pub args: String,
    pub task: Option<String>,
}

impl ConfirmRequest {
    pub fn to_json(&self) -> Value {
        json!({
            "agent": self.agent,
            "server": self.server,
            "tool": self.tool,
            "args": self.args,
            "task": self.task,
        })
    }
}

/// Asks the user. `Err`: could not ask (not attached, no answer in time,
/// broken connection); the guard denies then.
pub trait Confirmer {
    fn ask(&self, req: &ConfirmRequest) -> Result<Answer, String>;
}

/// The real one: a confirm stream to the attached user's bridge through
/// the session's forwarded socket. The handshake line carries
/// `"confirm": {agent, server, tool, args, task}`; the bridge answers one
/// line `{"ok":true,"answer":"once"|"task"|"deny"}` once the user has.
pub struct SocketConfirmer {
    pub socket: PathBuf,
    pub token: String,
    pub timeout: Duration,
}

impl SocketConfirmer {
    /// The confirmer for `reg`, when its user is attached.
    pub fn of(reg: &Registration) -> Option<Self> {
        let socket = reg.socket().filter(|s| s.exists())?;
        Some(SocketConfirmer {
            socket,
            token: reg.token()?,
            timeout: Duration::from_secs(CONFIRM_SECS),
        })
    }
}

/// The confirm handshake line.
pub fn confirm_hello(token: &str, req: &ConfirmRequest) -> String {
    format!(
        "{}\n",
        json!({"token": token, "name": req.server, "confirm": req.to_json()})
    )
}

/// The bridge's answer line to a confirm.
pub fn confirm_reply(a: Answer) -> String {
    format!("{}\n", json!({"ok": true, "answer": a.as_str()}))
}

/// Read a bridge's answer line.
pub fn parse_reply(line: &str) -> Result<Answer, String> {
    let v: Value = serde_json::from_str(line.trim()).map_err(|_| "a garbled answer".to_string())?;
    if v["ok"] != json!(true) {
        return Err(v["error"]
            .as_str()
            .unwrap_or("the user's machine refused the request")
            .to_string());
    }
    Ok(Answer::parse(v["answer"].as_str().unwrap_or_default()))
}

impl Confirmer for SocketConfirmer {
    #[cfg(unix)]
    fn ask(&self, req: &ConfirmRequest) -> Result<Answer, String> {
        use std::os::unix::net::UnixStream;
        let mut s = UnixStream::connect(&self.socket)
            .map_err(|e| format!("cannot reach the user's machine ({e})"))?;
        s.set_read_timeout(Some(self.timeout)).ok();
        s.set_write_timeout(Some(Duration::from_secs(5))).ok();
        s.write_all(confirm_hello(&self.token, req).as_bytes())
            .map_err(|e| format!("cannot reach the user's machine ({e})"))?;
        let mut line = String::new();
        match BufReader::new(&s).read_line(&mut line) {
            Ok(0) => Err("the user's machine closed the request".into()),
            Ok(_) => parse_reply(&line),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Err(format!("no answer within {}s", self.timeout.as_secs()))
            }
            Err(e) => Err(format!("the request broke off ({e})")),
        }
    }

    #[cfg(not(unix))]
    fn ask(&self, _: &ConfirmRequest) -> Result<Answer, String> {
        Err("confirm needs unix sockets".into())
    }
}

/// The guard's verdict on one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Not a local MCP tool.
    NotLocal,
    Deny(String),
    /// Go; record it. `confirm`: the user's answer when one was needed.
    Allow {
        server: String,
        tool: String,
        args: String,
        confirm: Option<&'static str>,
    },
}

/// What the guard knows about the call besides its name and arguments.
pub struct Call<'a> {
    pub session: &'a str,
    /// The agent's display name (for the confirm prompt).
    pub agent: &'a str,
    pub task: Option<&'a str>,
}

/// Check one call of `tool_name` with `args` against `reg` (the session's
/// registration). `confirmer`: asks the user when the name needs it
/// (`None`: the user is not attached).
pub fn check(
    tool_name: &str,
    args: &Value,
    reg: Option<&Registration>,
    call: &Call,
    confirmer: Option<&dyn Confirmer>,
) -> Verdict {
    let Some((server, tool)) = parse_tool(tool_name) else {
        return Verdict::NotLocal;
    };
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
        if !allowed.contains(&tool) {
            return Verdict::Deny(format!(
                "LOCAL MCP: tool `{tool}` of local MCP server `{server}` is not in its allowlist \
                 (allowed: {}). The user who registered it decides this on their machine \
                 (`jonggrang machine mcp tools {server}`); use an allowed tool or do without.",
                allowed.join(", ")
            ));
        }
    }
    let args = summary(args);
    let mut confirm = None;
    if reg.confirm.contains(&server) {
        if call.task.is_some_and(|t| reg.granted(t, &server, &tool)) {
            confirm = Some("task");
        } else {
            let Some(c) = confirmer else {
                return Verdict::Deny(format!(
                    "LOCAL MCP: `{tool_name}` needs the approval of the user who registered \
                     `{server}`, and they are not attached now. Try again later or do without."
                ));
            };
            let req = ConfirmRequest {
                agent: call.agent.to_string(),
                server: server.clone(),
                tool: tool.clone(),
                args: args.clone(),
                task: call.task.map(str::to_string),
            };
            match c.ask(&req) {
                Ok(Answer::Once) => confirm = Some("once"),
                Ok(Answer::Task) => {
                    if let Some(t) = call.task {
                        let _ = reg.grant(t, &server, &tool);
                    }
                    confirm = Some("task");
                }
                Ok(Answer::Deny) => {
                    return Verdict::Deny(format!(
                        "LOCAL MCP: the user denied `{tool_name}`. Do not retry it; do without \
                         or ask the lead."
                    ))
                }
                Err(why) => {
                    return Verdict::Deny(format!(
                        "LOCAL MCP: `{tool_name}` needs the user's approval and did not get it: \
                         {why}. Treated as denied."
                    ))
                }
            }
        }
    }
    Verdict::Allow {
        server,
        tool,
        args,
        confirm,
    }
}

/// The event data recorded for an allowed call.
pub fn event_data(server: &str, tool: &str, args: &str, confirm: Option<&str>) -> Value {
    let mut v = json!({"server": format!("local-{server}"), "tool": tool, "args": args});
    if let Some(c) = confirm {
        v["confirm"] = json!(c);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake {
        answer: Result<Answer, String>,
        seen: RefCell<Vec<ConfirmRequest>>,
    }

    impl Fake {
        fn new(answer: Result<Answer, String>) -> Self {
            Fake {
                answer,
                seen: RefCell::new(vec![]),
            }
        }
    }

    impl Confirmer for Fake {
        fn ask(&self, req: &ConfirmRequest) -> Result<Answer, String> {
            self.seen.borrow_mut().push(req.clone());
            self.answer.clone()
        }
    }

    fn reg(dir: Option<PathBuf>) -> Registration {
        Registration {
            session: "proj".into(),
            names: vec!["gh".into(), "chrome".into()],
            tools: [("gh".to_string(), vec!["echo".to_string()])].into(),
            confirm: vec!["chrome".into()],
            dir,
        }
    }

    fn call(task: Option<&str>) -> Call<'_> {
        Call {
            session: "proj",
            agent: "worker-1",
            task,
        }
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
    }

    #[test]
    fn missing_registration_and_unforwarded_names_are_denied() {
        let args = json!({});
        let v = check("mcp__local-gh__echo", &args, None, &call(None), None);
        assert!(
            matches!(&v, Verdict::Deny(r) if r.contains("no user has forwarded") && r.contains("`proj`")),
            "{v:?}"
        );
        let r = reg(None);
        let v = check("mcp__local-docs__x", &args, Some(&r), &call(None), None);
        assert!(
            matches!(&v, Verdict::Deny(r) if r.contains("`docs`")),
            "{v:?}"
        );
        assert_eq!(
            check(
                "mcp__jonggrang__task_next",
                &args,
                Some(&r),
                &call(None),
                None
            ),
            Verdict::NotLocal
        );
    }

    #[test]
    fn allowlist_is_enforced() {
        let r = reg(None);
        let a = json!({"text": "hi"});
        assert_eq!(
            check("mcp__local-gh__echo", &a, Some(&r), &call(None), None),
            Verdict::Allow {
                server: "gh".into(),
                tool: "echo".into(),
                args: r#"{"text":"hi"}"#.into(),
                confirm: None
            }
        );
        let v = check("mcp__local-gh__env", &a, Some(&r), &call(None), None);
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
    fn confirm_allow_once_task_deny_and_timeout() {
        let d = tempfile::tempdir().unwrap();
        let r = reg(Some(d.path().to_path_buf()));
        let a = json!({"url": "https://example.com"});
        let name = "mcp__local-chrome__navigate";
        // Not attached: denied without asking.
        let v = check(name, &a, Some(&r), &call(Some("t1")), None);
        assert!(
            matches!(&v, Verdict::Deny(m) if m.contains("not attached")),
            "{v:?}"
        );
        // Once: allowed, asked with the summary; asked again next time.
        let once = Fake::new(Ok(Answer::Once));
        let v = check(name, &a, Some(&r), &call(Some("t1")), Some(&once));
        assert!(
            matches!(
                &v,
                Verdict::Allow {
                    confirm: Some("once"),
                    ..
                }
            ),
            "{v:?}"
        );
        let req = once.seen.borrow()[0].clone();
        assert_eq!(
            (req.agent.as_str(), req.server.as_str(), req.tool.as_str()),
            ("worker-1", "chrome", "navigate")
        );
        assert!(req.args.contains("example.com"));
        assert!(!r.granted("t1", "chrome", "navigate"));
        // Deny and timeout (the confirmer's error) are denials.
        let no = Fake::new(Ok(Answer::Deny));
        let v = check(name, &a, Some(&r), &call(Some("t1")), Some(&no));
        assert!(
            matches!(&v, Verdict::Deny(m) if m.contains("denied")),
            "{v:?}"
        );
        let late = Fake::new(Err("no answer within 60s".into()));
        let v = check(name, &a, Some(&r), &call(Some("t1")), Some(&late));
        assert!(
            matches!(&v, Verdict::Deny(m) if m.contains("no answer within 60s")),
            "{v:?}"
        );
        // Task: remembered for that task and tool only.
        let task = Fake::new(Ok(Answer::Task));
        let v = check(name, &a, Some(&r), &call(Some("t1")), Some(&task));
        assert!(
            matches!(
                &v,
                Verdict::Allow {
                    confirm: Some("task"),
                    ..
                }
            ),
            "{v:?}"
        );
        let never = Fake::new(Err("must not ask".into()));
        let v = check(name, &a, Some(&r), &call(Some("t1")), Some(&never));
        assert!(
            matches!(
                &v,
                Verdict::Allow {
                    confirm: Some("task"),
                    ..
                }
            ),
            "{v:?}"
        );
        assert!(never.seen.borrow().is_empty());
        let v = check(name, &a, Some(&r), &call(Some("t2")), Some(&never));
        assert!(matches!(v, Verdict::Deny(_)));
        let v = check(
            "mcp__local-chrome__click",
            &a,
            Some(&r),
            &call(Some("t1")),
            Some(&never),
        );
        assert!(matches!(v, Verdict::Deny(_)));
    }

    #[cfg(unix)]
    #[test]
    fn socket_confirmer_talks_to_a_bridge_and_times_out() {
        use std::os::unix::net::UnixListener;
        let d = tempfile::tempdir().unwrap();
        let sock = d.path().join("s");
        let l = UnixListener::bind(&sock).unwrap();
        let tok = "ab".repeat(32);
        let req = ConfirmRequest {
            agent: "worker-1".into(),
            server: "chrome".into(),
            tool: "navigate".into(),
            args: "{}".into(),
            task: Some("t1".into()),
        };
        let t = std::thread::spawn(move || {
            // First stream: answer "task". Second: never answer.
            let (s, _) = l.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&s).read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(v["confirm"]["tool"], "navigate");
            assert_eq!(v["name"], "chrome");
            (&s).write_all(confirm_reply(Answer::Task).as_bytes())
                .unwrap();
            let (s2, _) = l.accept().unwrap();
            std::thread::sleep(Duration::from_millis(600));
            drop(s2);
            v["token"].as_str().unwrap().to_string()
        });
        let c = SocketConfirmer {
            socket: sock,
            token: tok.clone(),
            timeout: Duration::from_millis(200),
        };
        assert_eq!(c.ask(&req), Ok(Answer::Task));
        let late = c.ask(&req).unwrap_err();
        assert!(late.contains("no answer"), "{late}");
        assert_eq!(t.join().unwrap(), tok);
        assert!(parse_reply(r#"{"ok":false,"error":"nope"}"#)
            .unwrap_err()
            .contains("nope"));
        assert_eq!(
            parse_reply(r#"{"ok":true,"answer":"bogus"}"#),
            Ok(Answer::Deny)
        );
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
        assert!(r.confirm.is_empty() && r.socket().is_none());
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

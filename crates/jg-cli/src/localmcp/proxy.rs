//! `jonggrang mcp-proxy <name> --session S`: the `local-<name>` MCP server
//! an agent runs on the server. It reaches the attached user's machine
//! through the session's forwarded socket ([`super::forward`]) and pipes
//! MCP JSON-RPC lines both ways, applying the tools allowlist again.
//!
//! While the user is not attached it stays up: `initialize` succeeds (the
//! harness must not fail), `ping` answers, `tools/list` answers from the
//! tool list the user's machine sent with its last registration
//! ([`forward::State::listed`]), notifications are dropped and every other
//! request (a `tools/call` too) gets [`wire::not_connected`]. Each request
//! retries the socket; a new connection replays the agent's `initialize`
//! first.
//!
//! The proxy advertises `capabilities.tools.listChanged` and sends
//! `notifications/tools/list_changed` when it connects after having
//! answered offline, and when the session's registration changes for its
//! name (a [`Proxy::watch`] thread checks the state file's mtime), so a
//! harness started while the user was away picks up the live list.
use super::forward::{self, State};
use super::wire;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often [`Proxy::watch`] checks the registration file.
pub const WATCH_EVERY: Duration = Duration::from_secs(1);

/// The `tools/list_changed` notification line.
fn list_changed() -> String {
    format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})
    )
}

/// What of the registration concerns one name: a change of it tells the
/// agent its tool list changed.
#[derive(Debug, Clone, PartialEq, Default)]
struct View {
    forwarded: bool,
    attached: bool,
    tools: Vec<String>,
    listed: Option<Vec<Value>>,
}

fn view_of(st: Option<&State>, name: &str) -> View {
    let Some(st) = st else {
        return View::default();
    };
    View {
        forwarded: st.names.iter().any(|n| n == name),
        attached: st.dir.is_some(),
        tools: st.tools_of(name),
        listed: st.listed_of(name).cloned(),
    }
}

/// Flags the stdin side and the watcher share.
#[derive(Default)]
struct Flags {
    /// The agent sent `initialize`: notifications may go out.
    initialized: AtomicBool,
    /// A request was answered offline since the last connect.
    offline: AtomicBool,
    /// The proxy is dropped: the watcher ends.
    stop: AtomicBool,
}

/// The id the proxy gives a replayed `initialize`; its answer is dropped.
const REPLAY_ID: &str = "jg-proxy-init";

type Out = Arc<Mutex<Box<dyn Write + Send>>>;

fn emit(out: &Out, line: &str) {
    let mut o = out.lock().unwrap();
    let _ = o.write_all(line.as_bytes());
    if !line.ends_with('\n') {
        let _ = o.write_all(b"\n");
    }
    let _ = o.flush();
}

/// The cached tool list for `name`, under the current allowlist (`None`:
/// the user's machine never sent one).
fn cached_tools(base: &std::path::Path, session: &str, name: &str) -> Option<Vec<Value>> {
    let st = forward::load(base, session)?;
    if !st.names.iter().any(|n| n == name) {
        return None;
    }
    let l = st.listed_of(name)?;
    Some(wire::cacheable_tools(l, &st.tools_of(name)))
}

/// The answer to request `v` while not connected (`None`: say nothing).
/// Also the answer to a request still pending when the connection drops:
/// a `tools/list` in flight at detach gets the cached list, not an error.
fn offline_answer(base: &std::path::Path, session: &str, name: &str, v: &Value) -> Option<String> {
    let id = v.get("id").filter(|i| !i.is_null())?;
    let method = v["method"].as_str().unwrap_or_default();
    let cached = || cached_tools(base, session, name);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": v["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {"listChanged": true}},
            "serverInfo": {"name": format!("local-{name}"), "version": env!("CARGO_PKG_VERSION")},
            "instructions": wire::not_connected(name),
        }),
        "ping" => json!({}),
        "tools/list" => match cached() {
            Some(tools) => json!({ "tools": tools }),
            None => {
                return Some(wire::error_line(
                    id,
                    wire::NOT_CONNECTED_CODE,
                    &wire::not_connected(name),
                ))
            }
        },
        _ => {
            return Some(wire::error_line(
                id,
                wire::NOT_CONNECTED_CODE,
                &wire::not_connected(name),
            ))
        }
    };
    Some(format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "id": id, "result": result})
    ))
}

/// Where the session's registration lives and which one to read.
pub struct Proxy {
    name: String,
    session: String,
    base: PathBuf,
    out: Out,
    filter: Arc<Mutex<wire::ToolFilter>>,
    /// Requests sent and not answered, by id: answered as if offline
    /// ([`offline_answer`]) when the connection drops.
    pending: Arc<Mutex<HashMap<String, Value>>>,
    conn: Option<(UnixStream, Arc<Mutex<bool>>)>,
    init: Option<Value>,
    /// The id of the agent's own `initialize` sent live: its answer gets
    /// `listChanged`.
    init_id: Arc<Mutex<Option<String>>>,
    flags: Arc<Flags>,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.flags.stop.store(true, Ordering::SeqCst);
    }
}

/// Who is calling, as this server knows it: the agent's display name and
/// current task from the ledger (`JG_AGENT`; the project is `JG_ROOT`, else
/// the one around the cwd). Only shown in the user's confirm prompt,
/// labelled as reported by the server.
fn reported_caller() -> wire::Caller {
    let Some(agent) = std::env::var("JG_AGENT").ok().filter(|a| !a.is_empty()) else {
        return wire::Caller::default();
    };
    let root = std::env::var_os("JG_ROOT")
        .filter(|r| !r.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .and_then(|d| crate::project::find_marker(&d))
        });
    caller_in(agent, root.as_deref())
}

/// The caller `agent` (an id such as `a2`) as the board shows it: its
/// display name (the id when the ledger does not know it) and current task.
/// Never creates a ledger: a `root` without `.jonggrang/` is ignored.
fn caller_in(agent: String, root: Option<&std::path::Path>) -> wire::Caller {
    use jg_proto::Ledger as _;
    let ledger = root
        .filter(|r| r.join(".jonggrang").is_dir())
        .and_then(|r| jg_core::SqliteLedger::open(r).ok());
    let Some(l) = ledger else {
        return wire::Caller {
            agent: Some(agent),
            task: None,
        };
    };
    wire::Caller {
        task: l.current_task(&agent).ok().flatten().map(|t| t.id),
        agent: Some(l.get_agent(&agent).map(|a| a.name).unwrap_or(agent)),
    }
}

impl Proxy {
    pub fn new(name: &str, session: &str, base: PathBuf, out: Box<dyn Write + Send>) -> Self {
        let tools = forward::load(&base, session)
            .map(|s| s.tools_of(name))
            .unwrap_or_default();
        Proxy {
            name: name.to_string(),
            session: session.to_string(),
            base,
            out: Arc::new(Mutex::new(out)),
            filter: Arc::new(Mutex::new(wire::ToolFilter::new(name, &tools))),
            pending: Arc::default(),
            conn: None,
            init: None,
            init_id: Arc::default(),
            flags: Arc::default(),
        }
    }

    /// Watch the session's registration every `every`: when what concerns
    /// this name changes (forwarded or not, attached or not, allowlist,
    /// cached tool list), apply the new allowlist and, once the agent has
    /// initialized, send `notifications/tools/list_changed`. Ends when the
    /// proxy is dropped.
    pub fn watch(&self, every: Duration) {
        let path = forward::state_path(&self.base, &self.session);
        let (base, session, name) = (self.base.clone(), self.session.clone(), self.name.clone());
        let (out, filter, flags) = (
            Arc::clone(&self.out),
            Arc::clone(&self.filter),
            Arc::clone(&self.flags),
        );
        let stamp = move || {
            std::fs::metadata(&path)
                .ok()
                .map(|m| (m.modified().ok(), m.len()))
        };
        let mut seen = stamp();
        let mut last = view_of(forward::load(&base, &session).as_ref(), &name);
        std::thread::spawn(move || {
            while !flags.stop.load(Ordering::SeqCst) {
                std::thread::sleep(every);
                let now = stamp();
                if now == seen {
                    continue;
                }
                seen = now;
                let view = view_of(forward::load(&base, &session).as_ref(), &name);
                if view == last {
                    continue;
                }
                filter.lock().unwrap().allowed = view.tools.clone();
                last = view;
                if flags.initialized.load(Ordering::SeqCst) && !flags.stop.load(Ordering::SeqCst) {
                    emit(&out, &list_changed());
                }
            }
        });
    }

    fn alive(&self) -> bool {
        self.conn
            .as_ref()
            .is_some_and(|(_, up)| *up.lock().unwrap())
    }

    /// Open a stream to the user's machine and say hello. `None`: not
    /// attached (no registration, no socket, refused).
    fn dial(&self) -> Option<UnixStream> {
        let st: State = forward::load(&self.base, &self.session)?;
        if !st.names.contains(&self.name) {
            return None;
        }
        let token = st.token()?;
        let socket = st.socket()?;
        let mut s = match UnixStream::connect(&socket) {
            Ok(s) => s,
            Err(e) => {
                // The ssh connection that made it is gone: sshd leaves the file.
                if e.kind() == std::io::ErrorKind::ConnectionRefused {
                    forward::remove_dead_socket(&socket);
                }
                return None;
            }
        };
        s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
        s.write_all(wire::hello_as(&token, &self.name, &reported_caller()).as_bytes())
            .ok()?;
        let mut r = BufReader::new(s.try_clone().ok()?);
        let reply = wire::read_line_max(&mut r, wire::MAX_HANDSHAKE)?;
        let v: Value = serde_json::from_str(&reply).ok()?;
        if v["ok"] != json!(true) {
            return None;
        }
        s.set_read_timeout(None).ok()?;
        Some(s)
    }

    /// Connect when not connected; replays `initialize` unless `line` is
    /// one.
    fn connect(&mut self, sending_init: bool) -> bool {
        if self.alive() {
            return true;
        }
        self.conn = None;
        let Some(mut s) = self.dial() else {
            return false;
        };
        if !sending_init {
            if let Some(init) = &self.init {
                let mut replay = init.clone();
                replay["id"] = json!(REPLAY_ID);
                let done = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
                if s.write_all(format!("{replay}\n{done}\n").as_bytes())
                    .is_err()
                {
                    return false;
                }
            }
        }
        let Ok(read) = s.try_clone() else {
            return false;
        };
        let up = Arc::new(Mutex::new(true));
        let (out, filter, pending, flag, name, init_id) = (
            Arc::clone(&self.out),
            Arc::clone(&self.filter),
            Arc::clone(&self.pending),
            Arc::clone(&up),
            self.name.clone(),
            Arc::clone(&self.init_id),
        );
        let (base, session, flags) = (
            self.base.clone(),
            self.session.clone(),
            Arc::clone(&self.flags),
        );
        std::thread::spawn(move || {
            let mut r = BufReader::new(read);
            let mut line = String::new();
            loop {
                line.clear();
                match r.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let t = line.trim_end();
                if t.is_empty() {
                    continue;
                }
                let mut v: Value = serde_json::from_str(t).unwrap_or(Value::Null);
                if v["id"] == json!(REPLAY_ID) {
                    continue;
                }
                // The answer to the agent's initialize: we tell it when the
                // tool list changes, whatever the local server says.
                let mut patched = None;
                if v["result"].is_object() && v.get("method").is_none() {
                    let mut id = init_id.lock().unwrap();
                    if id.as_deref() == Some(wire::id_key(&v["id"]).as_str()) {
                        *id = None;
                        if !v["result"]["capabilities"].is_object() {
                            v["result"]["capabilities"] = json!({});
                        }
                        if !v["result"]["capabilities"]["tools"].is_object() {
                            v["result"]["capabilities"]["tools"] = json!({});
                        }
                        v["result"]["capabilities"]["tools"]["listChanged"] = json!(true);
                        patched = Some(v.to_string());
                    }
                }
                let t = patched.as_deref().unwrap_or(t);
                if !v["id"].is_null() && v.get("method").is_none() {
                    pending.lock().unwrap().remove(&wire::id_key(&v["id"]));
                }
                // A batch or non-JSON answer could not be filtered: dropped.
                if let Some(shown) = filter.lock().unwrap().response(t) {
                    emit(&out, &shown);
                }
            }
            // Down, under the pending lock: `handle` checks `up` under the
            // same lock before it records a request, so none is recorded
            // after this drain and left unanswered.
            let mut waiting = pending.lock().unwrap();
            *flag.lock().unwrap() = false;
            let mut left: Vec<Value> = waiting.drain().map(|(_, v)| v).collect();
            drop(waiting);
            left.sort_by_key(|v| v["id"].to_string());
            for req in left {
                if let Some(answer) = offline_answer(&base, &session, &name, &req) {
                    flags.offline.store(true, Ordering::SeqCst);
                    emit(&out, &answer);
                }
            }
        });
        self.conn = Some((s, up));
        if self.flags.offline.swap(false, Ordering::SeqCst)
            && self.flags.initialized.load(Ordering::SeqCst)
        {
            emit(&self.out, &list_changed());
        }
        true
    }

    /// One line from the agent.
    pub fn handle(&mut self, line: &str) {
        let line = line.trim_end();
        if line.is_empty() {
            return;
        }
        let v: Value = serde_json::from_str(line).unwrap_or(Value::Null);
        if let Err(refusal) = self.filter.lock().unwrap().request(line) {
            emit(&self.out, &refusal);
            return;
        }
        let is_init = v["method"] == json!("initialize");
        if is_init {
            self.init = Some(v.clone());
            self.flags.initialized.store(true, Ordering::SeqCst);
            *self.init_id.lock().unwrap() = Some(wire::id_key(&v["id"]));
        }
        if self.connect(is_init) {
            let has_id = !v["id"].is_null() && v.get("method").is_some();
            // Recorded only while the connection is up (checked under the
            // pending lock, as the reader drains it): a request sent after
            // the drop is answered offline below, not left waiting.
            let recorded = {
                let mut waiting = self.pending.lock().unwrap();
                let up = self
                    .conn
                    .as_ref()
                    .is_some_and(|(_, up)| *up.lock().unwrap());
                if up && has_id {
                    waiting.insert(wire::id_key(&v["id"]), v.clone());
                }
                up
            };
            if recorded {
                if let Some((s, _)) = self.conn.as_mut() {
                    if s.write_all(format!("{line}\n").as_bytes()).is_ok() {
                        return;
                    }
                }
            }
            self.conn = None;
            // The reader may have drained (and answered) it meanwhile.
            if recorded
                && has_id
                && self
                    .pending
                    .lock()
                    .unwrap()
                    .remove(&wire::id_key(&v["id"]))
                    .is_none()
            {
                return;
            }
        }
        if is_init {
            *self.init_id.lock().unwrap() = None;
        }
        if let Some(answer) = offline_answer(&self.base, &self.session, &self.name, &v) {
            self.flags.offline.store(true, Ordering::SeqCst);
            emit(&self.out, &answer);
        }
    }
}

/// `jonggrang mcp-proxy <name> --session S`: until stdin closes.
pub fn run(name: &str, session: &str) -> anyhow::Result<i32> {
    let base =
        wire::runtime_dir().ok_or_else(|| anyhow::anyhow!("no $XDG_RUNTIME_DIR or $HOME"))?;
    let mut p = Proxy::new(name, session, base, Box::new(std::io::stdout()));
    p.watch(WATCH_EVERY);
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        p.handle(&line);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Buf {
        fn lines(&self) -> Vec<Value> {
            String::from_utf8(self.0.lock().unwrap().clone())
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }
        fn wait(&self, n: usize) -> Vec<Value> {
            for _ in 0..200 {
                if self.lines().len() >= n {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            self.lines()
        }
    }

    fn tok() -> String {
        "7a".repeat(32)
    }

    #[test]
    fn caller_is_the_display_name_with_id_fallback() {
        use jg_proto::{AgentInfo, Ledger as _, Role};
        let d = tempfile::tempdir().unwrap();
        // No project there: the id as given, and no ledger is created.
        let c = caller_in("a2".into(), Some(d.path()));
        assert_eq!(c.agent.as_deref(), Some("a2"));
        assert!(!d.path().join(".jonggrang").exists());
        let l = jg_core::SqliteLedger::open(d.path()).unwrap();
        l.register_agent(AgentInfo {
            id: "a2".into(),
            name: "worker-1".into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
        let c = caller_in("a2".into(), Some(d.path()));
        assert_eq!(c.agent.as_deref(), Some("worker-1"));
        assert_eq!(c.task, None);
        // Unknown to the ledger: the id.
        let c = caller_in("a9".into(), Some(d.path()));
        assert_eq!(c.agent.as_deref(), Some("a9"));
    }

    #[test]
    fn not_connected_keeps_initialize_working() {
        let d = tempfile::tempdir().unwrap();
        let out = Buf::default();
        let mut p = Proxy::new("gh", "s", d.path().to_path_buf(), Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#);
        p.handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#);
        let l = out.lines();
        assert_eq!(l.len(), 3, "{l:?}");
        assert_eq!(l[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(l[0]["result"]["serverInfo"]["name"], "local-gh");
        assert_eq!(l[1]["id"], 2);
        assert_eq!(
            l[1]["error"]["message"],
            "local MCP gh is not connected: the user who registered it is not attached"
        );
        assert_eq!(l[2]["result"], json!({}));
    }

    /// A stand-in for the user's bridge: checks the hello, then echoes
    /// each request back as a result naming its method.
    fn fake_bridge(sock: PathBuf, names: Vec<String>, once: bool) -> std::thread::JoinHandle<()> {
        fake_bridge_seen(sock, names, once, Arc::default())
    }

    /// [`fake_bridge`] that also records every line it receives after the
    /// hello in `seen`.
    fn fake_bridge_seen(
        sock: PathBuf,
        names: Vec<String>,
        once: bool,
        seen: Arc<Mutex<Vec<String>>>,
    ) -> std::thread::JoinHandle<()> {
        let l = UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let s = s.unwrap();
                let mut w = s.try_clone().unwrap();
                let mut r = BufReader::new(s);
                let hello = wire::read_line_max(&mut r, wire::MAX_HANDSHAKE).unwrap();
                let h = wire::check_hello(&hello, &tok(), &names);
                match wire::reply(&h) {
                    Some(rep) => w.write_all(rep.as_bytes()).unwrap(),
                    None => continue,
                }
                if !matches!(h, wire::Handshake::Accept(_)) {
                    continue;
                }
                for line in r.lines() {
                    let line = line.unwrap();
                    seen.lock().unwrap().push(line.clone());
                    let v: Value = serde_json::from_str(&line).unwrap();
                    if v["id"].is_null() {
                        continue;
                    }
                    let result = if v["method"] == "tools/list" {
                        json!({"tools":[{"name":"echo"},{"name":"env"}]})
                    } else {
                        json!({"method": v["method"]})
                    };
                    let r = json!({"jsonrpc":"2.0","id":v["id"],"result":result});
                    w.write_all(format!("{r}\n").as_bytes()).unwrap();
                }
                if once {
                    break;
                }
            }
        })
    }

    #[test]
    fn connected_proxy_pipes_and_applies_the_allowlist() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let tools = forward::parse_tools(&["gh=echo".into()]).unwrap();
        let ch = forward::register(&base, "s", &["gh".into()], tools, &tok()).unwrap();
        let _b = fake_bridge(ch.state.socket().unwrap(), vec!["gh".into()], true);
        let out = Buf::default();
        let mut p = Proxy::new("gh", "s", base.clone(), Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"env"}}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"echo"}}"#);
        let l = out.wait(4);
        let by_id = |i: i64| l.iter().find(|v| v["id"] == i).unwrap().clone();
        assert_eq!(by_id(1)["result"]["method"], "initialize");
        assert_eq!(
            by_id(1)["result"]["capabilities"]["tools"]["listChanged"],
            true,
            "the live initialize answer advertises listChanged"
        );
        assert_eq!(by_id(2)["result"]["tools"], json!([{"name":"echo"}]));
        assert!(by_id(3)["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not allowed"));
        assert_eq!(by_id(4)["result"]["method"], "tools/call");
    }

    #[test]
    fn wrong_token_or_other_name_is_not_connected() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        // The bridge forwards only "docs": "gh" is refused.
        let ch = forward::register(&base, "s", &["gh".into()], Default::default(), &tok()).unwrap();
        let _b = fake_bridge(ch.state.socket().unwrap(), vec!["docs".into()], false);
        let out = Buf::default();
        let mut p = Proxy::new("gh", "s", base.clone(), Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":5,"method":"tools/list"}"#);
        assert!(out.lines()[0]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not connected"));
        // A wrong token in the token file: the bridge closes silently.
        std::fs::write(ch.state.token_file().unwrap(), "ab".repeat(32)).unwrap();
        let out2 = Buf::default();
        let mut p2 = Proxy::new("gh", "s", base, Box::new(out2.clone()));
        p2.handle(r#"{"jsonrpc":"2.0","id":6,"method":"tools/list"}"#);
        assert_eq!(out2.lines()[0]["error"]["code"], wire::NOT_CONNECTED_CODE);
    }

    #[test]
    fn reconnect_replays_initialize() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let out = Buf::default();
        let mut p = Proxy::new("gh", "s", base.clone(), Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
        assert_eq!(out.lines().len(), 1, "answered offline");
        // The user attaches.
        let ch = forward::register(&base, "s", &["gh".into()], Default::default(), &tok()).unwrap();
        let _b = fake_bridge(ch.state.socket().unwrap(), vec!["gh".into()], true);
        p.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"echo"}}"#);
        let l = out.wait(3);
        let answers: Vec<&Value> = l.iter().filter(|v| v.get("method").is_none()).collect();
        assert_eq!(
            answers.len(),
            2,
            "the replayed initialize's answer is dropped: {l:?}"
        );
        assert_eq!(answers[1]["result"]["method"], "tools/call");
        // Connected after answering offline: the agent is told to re-list.
        assert!(
            l.iter()
                .any(|v| v["method"] == "notifications/tools/list_changed"),
            "{l:?}"
        );
    }

    fn listed() -> std::collections::BTreeMap<String, Vec<Value>> {
        let mut m = std::collections::BTreeMap::new();
        m.insert(
            "gh".to_string(),
            vec![
                json!({"name":"echo","description":"says","inputSchema":{"type":"object"},"x":1}),
                json!({"name":"env","description":"reads"}),
            ],
        );
        m
    }

    #[test]
    fn offline_tools_list_answers_from_the_cached_allowlisted_list() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let tools = forward::parse_tools(&["gh=echo".into()]).unwrap();
        forward::register_with(&base, "s", &["gh".into()], tools, &[], listed(), &tok()).unwrap();
        forward::unregister(&base, "s").unwrap();
        let text = std::fs::read_to_string(forward::state_path(&base, "s")).unwrap();
        assert!(!text.contains("\"env\""), "never cached: {text}");
        let out = Buf::default();
        let mut p = Proxy::new("gh", "s", base, Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo"}}"#);
        let l = out.lines();
        assert_eq!(l[0]["result"]["capabilities"]["tools"]["listChanged"], true);
        assert_eq!(
            l[1]["result"]["tools"],
            json!([{"name":"echo","description":"says","inputSchema":{"type":"object"}}])
        );
        assert_eq!(l[2]["error"]["code"], wire::NOT_CONNECTED_CODE);
    }

    /// The race macOS CI hit at detach: the bridge's `shutdown` does not
    /// make the proxy's next write fail there, so requests reach a dying
    /// stream and are still pending at EOF. They are answered as offline
    /// ones are: `tools/list` from the cache, calls "not connected".
    #[test]
    fn requests_pending_when_the_connection_drops_are_answered_offline() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let tools = forward::parse_tools(&["gh=echo".into()]).unwrap();
        let ch = forward::register_with(&base, "s", &["gh".into()], tools, &[], listed(), &tok())
            .unwrap();
        // Accepts, reads two requests, hangs up without answering.
        let l = UnixListener::bind(ch.state.socket().unwrap()).unwrap();
        let bridge = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut w = s.try_clone().unwrap();
            let mut r = BufReader::new(s);
            let hello = wire::read_line_max(&mut r, wire::MAX_HANDSHAKE).unwrap();
            let h = wire::check_hello(&hello, &tok(), &["gh".into()]);
            w.write_all(wire::reply(&h).unwrap().as_bytes()).unwrap();
            let mut line = String::new();
            for _ in 0..2 {
                line.clear();
                r.read_line(&mut line).unwrap();
            }
        });
        let out = Buf::default();
        let mut p = Proxy::new("gh", "s", base, Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"echo"}}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
        bridge.join().unwrap();
        let l = out.wait(2);
        let by_id = |i: i64| l.iter().find(|v| v["id"] == i).cloned().unwrap();
        assert_eq!(
            by_id(3)["result"]["tools"],
            json!([{"name":"echo","description":"says","inputSchema":{"type":"object"}}]),
            "{l:?}"
        );
        assert_eq!(by_id(2)["error"]["code"], wire::NOT_CONNECTED_CODE);
        assert_eq!(l.len(), 2, "each answered once: {l:?}");
    }

    #[test]
    fn list_changed_on_registration_change_and_reconnect() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        forward::register(&base, "s", &["gh".into()], Default::default(), &tok()).unwrap();
        forward::unregister(&base, "s").unwrap();
        let out = Buf::default();
        let mut p = Proxy::new("gh", "s", base.clone(), Box::new(out.clone()));
        p.watch(Duration::from_millis(20));
        p.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        assert_eq!(out.lines().len(), 2);
        let changed = |out: &Buf| {
            out.lines()
                .iter()
                .filter(|v| v["method"] == "notifications/tools/list_changed")
                .count()
        };
        // The user attaches with a tool list: the registration changes.
        let ch = forward::register_with(
            &base,
            "s",
            &["gh".into()],
            Default::default(),
            &[],
            listed(),
            &tok(),
        )
        .unwrap();
        for _ in 0..200 {
            if changed(&out) >= 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(changed(&out), 1, "{:?}", out.lines());
        // The next request connects after offline answers: told again.
        let _b = fake_bridge(ch.state.socket().unwrap(), vec!["gh".into()], true);
        p.handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
        let l = out.wait(5);
        assert_eq!(changed(&out), 2, "{l:?}");
        assert_eq!(
            l.iter().find(|v| v["id"] == 3).unwrap()["result"]["tools"],
            json!([{"name":"echo"},{"name":"env"}])
        );
        // A detach (registration changes again) is announced too.
        forward::unregister(&base, "s").unwrap();
        for _ in 0..200 {
            if changed(&out) >= 3 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(changed(&out), 3);
    }

    #[test]
    fn batch_is_refused_and_never_reaches_the_bridge() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let tools = forward::parse_tools(&["gh=echo".into()]).unwrap();
        let ch = forward::register(&base, "s", &["gh".into()], tools, &tok()).unwrap();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let _b = fake_bridge_seen(
            ch.state.socket().unwrap(),
            vec!["gh".into()],
            true,
            Arc::clone(&seen),
        );
        let out = Buf::default();
        let mut p = Proxy::new("gh", "s", base.clone(), Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
        p.handle(r#"[{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"env"}}]"#);
        p.handle("not json");
        p.handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo"}}"#);
        let l = out.wait(4);
        assert_eq!(l.len(), 4, "{l:?}");
        let batch = l
            .iter()
            .find(|v| v["error"]["code"] == -32600)
            .expect("batch refused");
        assert_eq!(batch["id"], Value::Null);
        assert!(l.iter().any(|v| v["error"]["code"] == -32700));
        assert_eq!(
            l.iter().find(|v| v["id"] == 3).unwrap()["result"]["method"],
            "tools/call"
        );
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2, "only initialize and the echo call: {seen:?}");
        assert!(seen.iter().all(|l| l.starts_with('{')), "{seen:?}");
    }
}

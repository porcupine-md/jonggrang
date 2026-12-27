//! The local half of local MCP forwarding: the bridge an attach runs on the
//! user's own machine (docs/local-mcp.md).
//!
//! A unix socket `b` in a fresh 0700 dir under [`wire::runtime_dir`]; the
//! attach's `ssh -R` connects the server's socket to it. Each stream starts
//! with the [`wire`] handshake: a wrong token closes it without a word, a
//! name not forwarded gets a refusal. An accepted stream gets its own local
//! MCP: a fresh stdio process (command, args, env, cwd from the registry
//! entry), or, for an http entry, one curl POST per JSON-RPC message with
//! the entry's url and headers in a 0600 curl config file (never argv).
//!
//! The bridge's own [`wire::ToolFilter`] is the authority on the tools
//! allowlist: it holds even if the server side were bypassed (an agent can
//! run `jonggrang mcp-proxy` from bash), and refuses batches and lines that
//! are not one JSON object.
//!
//! For an entry with `confirm = true` the bridge is also the authority on
//! confirmation: every `tools/call` is held here, not forwarded, until the
//! local [`Broker`] has the user's answer (docs/local-mcp.md, "Confirm").
use super::confirm::{self, Broker};
use super::store::{Entry, Transport};
use super::wire::{self, Handshake};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Longest JSON-RPC line passed either way.
const MAX_LINE: usize = 64 << 20;

/// How long a new stream has to send its handshake.
const HELLO_SECS: u64 = 10;

/// One open stream, so a reload can close it.
struct Active {
    name: String,
    /// The entry it was opened with: a changed entry closes it.
    entry: Entry,
    stream: UnixStream,
}

struct Shared {
    token: String,
    dir: PathBuf,
    entries: Mutex<BTreeMap<String, Entry>>,
    active: Mutex<BTreeMap<u64, Active>>,
    next: AtomicU64,
    confirm: Arc<Broker>,
}

/// A running bridge. Dropping it stops it, closes its streams and removes
/// its dir.
pub struct Bridge {
    shared: Arc<Shared>,
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    accept: Option<std::thread::JoinHandle<()>>,
}

impl Bridge {
    /// Listen in a fresh private dir under `base`, accepting streams that
    /// present `token` and name one of `entries`. Calls of confirm entries
    /// wait for `confirm`.
    pub fn start(
        base: &Path,
        token: &str,
        entries: Vec<Entry>,
        confirm: Arc<Broker>,
    ) -> std::io::Result<Bridge> {
        let dir = base.join(wire::random_hex(8)?);
        wire::private_dir(&dir)?;
        let socket = dir.join("b");
        let listener = UnixListener::bind(&socket)?;
        listener.set_nonblocking(true)?;
        let shared = Arc::new(Shared {
            token: token.to_string(),
            dir,
            entries: Mutex::new(BTreeMap::new()),
            active: Mutex::new(BTreeMap::new()),
            next: AtomicU64::new(0),
            confirm,
        });
        let stop = Arc::new(AtomicBool::new(false));
        let mut bridge = Bridge {
            shared: Arc::clone(&shared),
            socket,
            stop: Arc::clone(&stop),
            accept: None,
        };
        bridge.set_entries(entries);
        bridge.accept = Some(std::thread::spawn(move || {
            accept_loop(listener, shared, stop)
        }));
        Ok(bridge)
    }

    /// The socket the attach forwards to.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// The bridge's private dir.
    #[cfg(test)]
    pub fn dir(&self) -> &Path {
        &self.shared.dir
    }

    /// The forwarded names, sorted.
    #[cfg(test)]
    pub fn names(&self) -> Vec<String> {
        self.shared
            .entries
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    }

    /// Forward `entries` from now on. Open streams of an entry that is gone
    /// or changed are closed (their next request reconnects onto the new
    /// entry, or is refused).
    pub fn set_entries(&self, entries: Vec<Entry>) {
        let map: BTreeMap<String, Entry> =
            entries.into_iter().map(|e| (e.name.clone(), e)).collect();
        for (name, old) in self.shared.entries.lock().unwrap().iter() {
            if map.get(name) != Some(old) {
                self.shared.confirm.forget(name);
            }
        }
        let mut active = self.shared.active.lock().unwrap();
        active.retain(|_, a| {
            let keep = map.get(&a.name) == Some(&a.entry);
            if !keep {
                let _ = a.stream.shutdown(std::net::Shutdown::Both);
            }
            keep
        });
        *self.shared.entries.lock().unwrap() = map;
    }

    /// Open streams right now.
    #[cfg(test)]
    fn open_streams(&self) -> usize {
        self.shared.active.lock().unwrap().len()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.accept.take() {
            let _ = t.join();
        }
        self.set_entries(Vec::new());
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_dir_all(&self.shared.dir);
    }
}

fn accept_loop(listener: UnixListener, shared: Arc<Shared>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((s, _)) => {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || {
                    let _ = s.set_nonblocking(false);
                    serve(s, &shared);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// One stream: handshake, then the entry's MCP until either side closes.
fn serve(stream: UnixStream, shared: &Shared) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(HELLO_SECS)));
    let Ok(read) = stream.try_clone() else {
        return;
    };
    let mut r = BufReader::new(read);
    let Some(line) = wire::read_line_max(&mut r, wire::MAX_HANDSHAKE) else {
        return;
    };
    let names: Vec<String> = shared.entries.lock().unwrap().keys().cloned().collect();
    let h = wire::check_hello(&line, &shared.token, &names);
    let mut w = &stream;
    let name = match h {
        Handshake::Drop => return,
        Handshake::Refuse(_) => {
            if let Some(reply) = wire::reply(&h) {
                let _ = w.write_all(reply.as_bytes());
            }
            return;
        }
        Handshake::Accept(ref n) => n.clone(),
    };
    let caller = wire::caller(&line);
    let Some(entry) = shared.entries.lock().unwrap().get(&name).cloned() else {
        return;
    };
    let _ = stream.set_read_timeout(None);
    let Ok(keep) = stream.try_clone() else {
        return;
    };
    let id = shared.next.fetch_add(1, Ordering::SeqCst);
    shared.active.lock().unwrap().insert(
        id,
        Active {
            name: name.clone(),
            entry: entry.clone(),
            stream: keep,
        },
    );
    if w.write_all(wire::reply(&h).unwrap_or_default().as_bytes())
        .is_ok()
    {
        let filter = Arc::new(Mutex::new(wire::ToolFilter::new(&name, &entry.tools)));
        let mut gate = Gate::start(
            r,
            &stream,
            Arc::clone(&filter),
            entry.confirm.then(|| Arc::clone(&shared.confirm)),
            caller,
        );
        match &entry.transport {
            Transport::Stdio { .. } => pipe_stdio(&entry, &mut gate, &stream, filter),
            Transport::Http { url, headers } => {
                pipe_http(&shared.dir, url, headers, &mut gate, &stream, filter)
            }
        }
    }
    shared.active.lock().unwrap().remove(&id);
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

/// The agent's side of one stream: lines read on their own thread (so a
/// closed stream is seen while a call is held), checked by the allowlist
/// and, for a confirm entry, held until the user answers.
struct Gate {
    lines: std::sync::mpsc::Receiver<String>,
    closed: Arc<AtomicBool>,
    out: UnixStream,
    filter: Arc<Mutex<wire::ToolFilter>>,
    confirm: Option<Arc<Broker>>,
    caller: wire::Caller,
}

impl Gate {
    fn start(
        mut from_agent: BufReader<UnixStream>,
        stream: &UnixStream,
        filter: Arc<Mutex<wire::ToolFilter>>,
        confirm: Option<Arc<Broker>>,
        caller: wire::Caller,
    ) -> Gate {
        let (tx, lines) = std::sync::mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let c = Arc::clone(&closed);
        std::thread::spawn(move || {
            while let Some(line) = wire::read_line_max(&mut from_agent, MAX_LINE) {
                if tx.send(line).is_err() {
                    break;
                }
            }
            c.store(true, Ordering::SeqCst);
        });
        Gate {
            lines,
            closed,
            out: stream.try_clone().expect("clone the stream"),
            filter,
            confirm,
            caller,
        }
    }

    /// The next line to forward. Refused or denied lines are answered
    /// here. `None`: the stream closed.
    fn next(&mut self) -> Option<String> {
        loop {
            let line = self.lines.recv().ok()?;
            if line.trim().is_empty() {
                continue;
            }
            let checked = self.filter.lock().unwrap().request(&line);
            if let Err(answer) = checked {
                if !send(&self.out, &answer) {
                    return None;
                }
                continue;
            }
            match self.held(&line) {
                Ok(()) => return Some(line),
                Err(answer) => {
                    if !send(&self.out, &answer) {
                        return None;
                    }
                }
            }
        }
    }

    /// A confirm entry's `tools/call`: ask the local user first.
    fn held(&self, line: &str) -> Result<(), String> {
        let Some(broker) = &self.confirm else {
            return Ok(());
        };
        let v: Value = serde_json::from_str(line).unwrap_or(Value::Null);
        if v["method"] != "tools/call" {
            return Ok(());
        }
        let server = self.filter.lock().unwrap().server.clone();
        let tool = v["params"]["name"].as_str().unwrap_or_default().to_string();
        let req = confirm::Request {
            server: server.clone(),
            tool: tool.clone(),
            agent: self.caller.agent.clone(),
            task: self.caller.task.clone(),
            args: jg_hook::localmcp::summary(&v["params"]["arguments"]),
        };
        let why = match broker.ask(req, &self.closed) {
            Ok(_) => return Ok(()),
            Err(confirm::Refusal::Denied) => "denied by the user".to_string(),
            Err(confirm::Refusal::TimedOut) => format!(
                "denied by the user: no answer within {}s",
                confirm::CONFIRM_SECS
            ),
            Err(confirm::Refusal::Gone) => "denied by the user: the request was withdrawn".into(),
        };
        Err(wire::error_line(
            &v["id"],
            -32001,
            &format!("local MCP {server}.{tool}: {why}"),
        ))
    }
}

/// The request id [`list_tools`] gives its `tools/list`.
pub const LIST_ID: &str = "jg-tools";

/// `tools/list` of the forwarded server `name`, asked through the bridge
/// on `socket` like an agent would (so the bridge's allowlist and transport
/// apply): `initialize`, `notifications/initialized`, `tools/list`, within
/// `timeout` in all. `None`: no answer (the server failed to start, timed
/// out or answered an error). The tools are as the server sent them: the
/// caller cuts them down with [`wire::cacheable_tools`].
pub fn list_tools(socket: &Path, token: &str, name: &str, timeout: Duration) -> Option<Vec<Value>> {
    let deadline = std::time::Instant::now() + timeout;
    let mut s = UnixStream::connect(socket).ok()?;
    s.set_write_timeout(Some(timeout)).ok()?;
    s.set_read_timeout(Some(timeout)).ok()?;
    s.write_all(wire::hello_as(token, name, &wire::Caller::default()).as_bytes())
        .ok()?;
    let mut r = BufReader::new(s.try_clone().ok()?);
    let ok: Value =
        serde_json::from_str(&wire::read_line_max(&mut r, wire::MAX_HANDSHAKE)?).ok()?;
    if ok["ok"] != serde_json::json!(true) {
        return None;
    }
    let wait_for = |id: &str, r: &mut BufReader<UnixStream>| -> Option<Value> {
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return None;
            }
            r.get_ref().set_read_timeout(Some(left)).ok()?;
            let line = wire::read_line_max(r, MAX_LINE)?;
            let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            if v["id"] == id && v.get("method").is_none() {
                return Some(v);
            }
        }
    };
    let init = serde_json::json!({"jsonrpc": "2.0", "id": "jg-init", "method": "initialize",
        "params": {"protocolVersion": super::probe::PROTOCOL, "capabilities": {},
                   "clientInfo": {"name": "jonggrang", "version": env!("CARGO_PKG_VERSION")}}});
    s.write_all(format!("{init}\n").as_bytes()).ok()?;
    wait_for("jg-init", &mut r)?.get("result")?;
    let done = serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let list = serde_json::json!({"jsonrpc": "2.0", "id": LIST_ID, "method": "tools/list"});
    s.write_all(format!("{done}\n{list}\n").as_bytes()).ok()?;
    let v = wait_for(LIST_ID, &mut r)?;
    let _ = s.shutdown(std::net::Shutdown::Both);
    v["result"]["tools"].as_array().cloned()
}

fn send(mut w: &UnixStream, line: &str) -> bool {
    let line = line.trim_end_matches('\n');
    w.write_all(format!("{line}\n").as_bytes()).is_ok()
}

/// Spawn `cmd`, retrying a moment on ETXTBSY (a parallel fork may still
/// hold a just-written executable open).
fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(26) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            r => return r,
        }
    }
}

/// A stdio entry: one local process for this stream.
fn pipe_stdio(
    entry: &Entry,
    gate: &mut Gate,
    stream: &UnixStream,
    filter: Arc<Mutex<wire::ToolFilter>>,
) {
    let Ok(mut cmd) = super::probe::command(&entry.transport) else {
        return;
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match spawn(&mut cmd) {
        Ok(c) => c,
        Err(e) => {
            // Answer the first request so the agent sees why.
            if let Some(line) = gate.next() {
                let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                if !v["id"].is_null() {
                    let msg = format!("local MCP {} could not start: {e}", entry.name);
                    send(stream, &wire::error_line(&v["id"], -32603, &msg));
                }
            }
            return;
        }
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    let Ok(out) = stream.try_clone() else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    let back_filter = Arc::clone(&filter);
    let back = std::thread::spawn(move || {
        let mut r = BufReader::new(stdout);
        while let Some(line) = wire::read_line_max(&mut r, MAX_LINE) {
            if line.trim().is_empty() {
                continue;
            }
            let shown = back_filter.lock().unwrap().response(&line);
            if let Some(shown) = shown {
                if !send(&out, &shown) {
                    break;
                }
            }
        }
        // The process ended: so does the stream.
        let _ = out.shutdown(std::net::Shutdown::Both);
    });
    while let Some(line) = gate.next() {
        if stdin
            .write_all(format!("{line}\n").as_bytes())
            .and_then(|_| stdin.flush())
            .is_err()
        {
            break;
        }
    }
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let _ = stream.shutdown(std::net::Shutdown::Both);
    let _ = back.join();
}

/// A value inside double quotes in a curl config file.
fn curl_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The curl config for one POST: url, headers, the session id, where to
/// dump the response headers. Kept in a 0600 file, never on argv.
pub fn curl_config(
    url: &str,
    headers: &BTreeMap<String, String>,
    session: Option<&str>,
    dump: &Path,
) -> anyhow::Result<String> {
    let bad = |s: &str| s.contains(['\n', '\r', '\0']);
    if bad(url)
        || headers
            .iter()
            .any(|(k, v)| bad(k) || bad(v) || k.contains(':'))
    {
        anyhow::bail!("bad url or header: no line breaks, no ':' in header names");
    }
    let mut c = String::new();
    c.push_str(&format!("url = {}\n", curl_quote(url)));
    c.push_str("request = \"POST\"\n");
    c.push_str("silent\nshow-error\n");
    c.push_str("header = \"Content-Type: application/json\"\n");
    c.push_str("header = \"Accept: application/json, text/event-stream\"\n");
    for (k, v) in headers {
        c.push_str(&format!("header = {}\n", curl_quote(&format!("{k}: {v}"))));
    }
    if let Some(s) = session.filter(|s| !bad(s)) {
        c.push_str(&format!(
            "header = {}\n",
            curl_quote(&format!("Mcp-Session-Id: {s}"))
        ));
    }
    c.push_str(&format!(
        "dump-header = {}\n",
        curl_quote(&dump.to_string_lossy())
    ));
    c.push_str("data-binary = \"@-\"\n");
    Ok(c)
}

/// The JSON-RPC messages in an http answer: one JSON object or array, or
/// SSE `data:` lines.
pub fn parse_http_body(body: &str) -> Vec<Value> {
    let t = body.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return match v {
            Value::Array(items) => items,
            Value::Null => Vec::new(),
            v => vec![v],
        };
    }
    let mut out = Vec::new();
    let mut data = String::new();
    let flush = |data: &mut String, out: &mut Vec<Value>| {
        if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
            out.push(v);
        }
        data.clear();
    };
    for line in t.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(d) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(d.strip_prefix(' ').unwrap_or(d));
        } else if line.is_empty() {
            flush(&mut data, &mut out);
        }
    }
    flush(&mut data, &mut out);
    out
}

/// The `Mcp-Session-Id` in dumped response headers.
pub fn session_header(headers: &str) -> Option<String> {
    headers.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case("mcp-session-id")
            .then(|| v.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

/// One POST of `line` through curl. `Ok(body)`.
fn post(
    dir: &Path,
    url: &str,
    headers: &BTreeMap<String, String>,
    session: &mut Option<String>,
    line: &str,
) -> anyhow::Result<String> {
    let tag = wire::random_hex(6)?;
    let cfg = dir.join(format!("curl-{tag}"));
    let dump = dir.join(format!("hdr-{tag}"));
    wire::write_private(
        &cfg,
        curl_config(url, headers, session.as_deref(), &dump)?.as_bytes(),
    )?;
    let mut run = || -> anyhow::Result<String> {
        let mut child = spawn(
            Command::new("curl")
                .arg("-K")
                .arg(&cfg)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        )?;
        if let Some(mut i) = child.stdin.take() {
            i.write_all(line.as_bytes())?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            anyhow::bail!("{}", err.lines().next().unwrap_or("curl failed").trim());
        }
        if let Some(s) = std::fs::read_to_string(&dump)
            .ok()
            .and_then(|h| session_header(&h))
        {
            *session = Some(s);
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let r = run();
    let _ = std::fs::remove_file(&cfg);
    let _ = std::fs::remove_file(&dump);
    r
}

/// An http entry: each request through curl, in order.
fn pipe_http(
    dir: &Path,
    url: &str,
    headers: &BTreeMap<String, String>,
    gate: &mut Gate,
    stream: &UnixStream,
    filter: Arc<Mutex<wire::ToolFilter>>,
) {
    let mut session = None;
    let name = filter.lock().unwrap().server.clone();
    while let Some(line) = gate.next() {
        let id = serde_json::from_str::<Value>(&line).unwrap_or(Value::Null)["id"].clone();
        match post(dir, url, headers, &mut session, &line) {
            Ok(body) => {
                let msgs = parse_http_body(&body);
                if msgs.is_empty() && !id.is_null() {
                    let msg = format!("local MCP {name}: no JSON-RPC answer from the server");
                    send(stream, &wire::error_line(&id, -32603, &msg));
                }
                for m in msgs {
                    let shown = filter.lock().unwrap().response(&m.to_string());
                    if let Some(shown) = shown {
                        if !send(stream, &shown) {
                            return;
                        }
                    }
                }
            }
            Err(e) => {
                if !id.is_null() {
                    let msg = format!("local MCP {name}: http request failed: {e}");
                    send(stream, &wire::error_line(&id, -32603, &msg));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::localmcp::store::Scope;
    use serde_json::json;

    fn tok() -> String {
        "ab".repeat(32)
    }

    /// A stdio entry running `script` under sh.
    fn sh_entry(name: &str, script: &str, tools: &[&str]) -> Entry {
        Entry {
            name: name.into(),
            enabled: true,
            confirm: false,
            tools: tools.iter().map(|t| t.to_string()).collect(),
            scope: Scope::everywhere(),
            transport: Transport::Stdio {
                command: "sh".into(),
                args: vec!["-c".into(), script.into()],
                cwd: None,
                env: BTreeMap::new(),
            },
        }
    }

    /// Answers every line with a tools/list result of echo and env, or
    /// echoes a tools/call back as its result.
    const SERVER: &str = r#"while IFS= read -r l; do case "$l" in *tools/list*) printf '%s\n' '{"jsonrpc":"2.0","id":"l","result":{"tools":[{"name":"echo"},{"name":"env"}]}}';; *) printf '{"jsonrpc":"2.0","id":9,"result":{"seen":%s}}\n' "$l";; esac; done"#;

    fn dial(b: &Bridge, token: &str, name: &str) -> (UnixStream, BufReader<UnixStream>) {
        let mut s = UnixStream::connect(b.socket()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(wire::hello(token, name).as_bytes()).unwrap();
        let r = BufReader::new(s.try_clone().unwrap());
        (s, r)
    }

    fn line(r: &mut BufReader<UnixStream>) -> Option<Value> {
        let l = wire::read_line_max(r, MAX_LINE)?;
        Some(serde_json::from_str(&l).unwrap())
    }

    /// Answers initialize and tools/list by the ids `list_tools` uses.
    const LISTER: &str = r#"while IFS= read -r l; do case "$l" in *jg-init*) printf '%s\n' '{"jsonrpc":"2.0","id":"jg-init","result":{"capabilities":{}}}';; *tools/list*) printf '%s\n' '{"jsonrpc":"2.0","method":"notifications/message"}' '{"jsonrpc":"2.0","id":"jg-tools","result":{"tools":[{"name":"echo","description":"d"},{"name":"env"}]}}';; esac; done"#;

    #[test]
    fn list_tools_asks_through_the_bridge_with_its_allowlist() {
        let d = tempfile::tempdir().unwrap();
        let b = Bridge::start(
            d.path(),
            &tok(),
            vec![
                sh_entry("gh", LISTER, &["echo"]),
                sh_entry("dead", "exit 3", &[]),
            ],
            broker(&d),
        )
        .unwrap();
        let t = list_tools(b.socket(), &tok(), "gh", Duration::from_secs(10)).unwrap();
        assert_eq!(t, vec![json!({"name":"echo","description":"d"})]);
        assert_eq!(
            list_tools(b.socket(), &tok(), "dead", Duration::from_secs(5)),
            None
        );
        assert_eq!(
            list_tools(b.socket(), &tok(), "nope", Duration::from_secs(5)),
            None
        );
    }

    #[test]
    fn bridge_accepts_refuses_and_drops() {
        let d = tempfile::tempdir().unwrap();
        let b = Bridge::start(
            d.path(),
            &tok(),
            vec![sh_entry("gh", SERVER, &[])],
            broker(&d),
        )
        .unwrap();
        let dir = b.dir().to_path_buf();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(
                &std::fs::metadata(&dir).unwrap().permissions()
            ) & 0o777,
            0o700
        );
        // Wrong token: closed without a word.
        let (_s, mut r) = dial(&b, &"cd".repeat(32), "gh");
        assert_eq!(line(&mut r), None);
        // Name not forwarded: refused.
        let (_s, mut r) = dial(&b, &tok(), "docs");
        let v = line(&mut r).unwrap();
        assert_eq!(v["ok"], json!(false));
        assert!(v["error"].as_str().unwrap().contains("not forwarded"));
        assert_eq!(line(&mut r), None);
        // Accepted: piped to the local process.
        let (mut s, mut r) = dial(&b, &tok(), "gh");
        assert_eq!(line(&mut r).unwrap()["ok"], json!(true));
        s.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"tools/call\",\"params\":{\"name\":\"echo\"}}\n")
            .unwrap();
        let v = line(&mut r).unwrap();
        assert_eq!(v["result"]["seen"]["params"]["name"], "echo", "{v}");
        drop(b);
        assert!(!dir.exists(), "the bridge dir goes with the bridge");
    }

    #[test]
    fn bridge_enforces_the_allowlist_itself() {
        let d = tempfile::tempdir().unwrap();
        let b = Bridge::start(
            d.path(),
            &tok(),
            vec![sh_entry("gh", SERVER, &["echo"])],
            broker(&d),
        )
        .unwrap();
        let (mut s, mut r) = dial(&b, &tok(), "gh");
        assert_eq!(line(&mut r).unwrap()["ok"], json!(true));
        s.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"l\",\"method\":\"tools/list\"}\n")
            .unwrap();
        let v = line(&mut r).unwrap();
        let tools: Vec<&str> = v["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(tools, ["echo"]);
        s.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{\"name\":\"env\"}}\n")
            .unwrap();
        let v = line(&mut r).unwrap();
        assert_eq!(v["id"], 5);
        assert!(v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not allowed"));
        s.write_all(b"[{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{\"name\":\"env\"}}]\n")
            .unwrap();
        let v = line(&mut r).unwrap();
        assert_eq!(v["error"]["code"], -32600);
        s.write_all(b"42\n").unwrap();
        assert!(line(&mut r).unwrap()["error"].is_object());
    }

    fn broker(d: &tempfile::TempDir) -> Arc<Broker> {
        Broker::start(d.path()).unwrap()
    }

    fn call(id: u64, tool: &str) -> String {
        format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":tool,"arguments":{"url":"https://x"}}})
        )
    }

    /// Wait until the broker holds `n` requests.
    fn held(b: &Broker, n: usize) -> Vec<(u64, confirm::Request)> {
        for _ in 0..500 {
            let p = b.pending();
            if p.len() == n {
                return p;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never {n} held");
    }

    /// An agent-equivalent: opens the socket itself with the right token
    /// (as `jonggrang mcp-proxy` run from bash would) and calls a confirm
    /// entry's tool. Nothing reaches the local MCP until the local user
    /// allows; deny and timeout answer with an error.
    #[test]
    fn confirm_calls_are_held_until_the_local_user_answers() {
        let d = tempfile::tempdir().unwrap();
        let mark = d.path().join("ran");
        // Every forwarded line is appended to `ran`, then echoed.
        let script = format!(
            r#"while IFS= read -r l; do printf '%s\n' "$l" >> '{}'; printf '{{"jsonrpc":"2.0","id":1,"result":{{"seen":%s}}}}\n' "$l"; done"#,
            mark.display()
        );
        let mut e = sh_entry("chrome", &script, &[]);
        e.confirm = true;
        let brk = Broker::start_with(d.path(), Duration::from_millis(700)).unwrap();
        let b = Bridge::start(d.path(), &tok(), vec![e], Arc::clone(&brk)).unwrap();
        let mut s = UnixStream::connect(b.socket()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let c = wire::Caller {
            agent: Some("worker-2".into()),
            task: Some("foo".into()),
        };
        s.write_all(wire::hello_as(&tok(), "chrome", &c).as_bytes())
            .unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        assert_eq!(line(&mut r).unwrap()["ok"], json!(true));
        let ran = || std::fs::read_to_string(&mark).unwrap_or_default();
        // tools/list passes unasked.
        s.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"tools/list\"}\n")
            .unwrap();
        line(&mut r).unwrap();
        // Held: not forwarded until allowed.
        s.write_all(call(1, "navigate").as_bytes()).unwrap();
        let p = held(&brk, 1);
        assert_eq!(p[0].1.tool, "navigate");
        assert_eq!(p[0].1.agent.as_deref(), Some("worker-2"));
        assert!(p[0].1.args.contains("https://x"));
        assert!(!ran().contains("navigate"), "forwarded before the answer");
        brk.answer(p[0].0, confirm::Answer::Once);
        let v = line(&mut r).unwrap();
        assert_eq!(v["result"]["seen"]["params"]["name"], "navigate");
        // Deny: an error for that id, nothing forwarded.
        s.write_all(call(2, "click").as_bytes()).unwrap();
        let p = held(&brk, 1);
        brk.answer(p[0].0, confirm::Answer::Deny);
        let v = line(&mut r).unwrap();
        assert_eq!(v["id"], 2);
        assert!(v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("denied by the user"));
        // Timeout: denied too.
        s.write_all(call(3, "click").as_bytes()).unwrap();
        let v = line(&mut r).unwrap();
        assert_eq!(v["id"], 3);
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .contains("no answer"),
            "{v}"
        );
        assert!(!ran().contains("click"));
        // A forged server-side grant changes nothing: the bridge never
        // reads one (grants live in the broker's memory only).
        std::fs::write(b.dir().join("grants"), "foo\tchrome\tclick\n").unwrap();
        s.write_all(call(4, "click").as_bytes()).unwrap();
        held(&brk, 1);
        assert!(!ran().contains("click"));
        // The stream closes while held: the request disappears.
        drop(r);
        let _ = s.shutdown(std::net::Shutdown::Both);
        held(&brk, 0);
    }

    #[test]
    fn reload_closes_streams_of_removed_or_changed_entries() {
        let d = tempfile::tempdir().unwrap();
        let gh = sh_entry("gh", SERVER, &[]);
        let docs = sh_entry("docs", SERVER, &[]);
        let b =
            Bridge::start(d.path(), &tok(), vec![gh.clone(), docs.clone()], broker(&d)).unwrap();
        let (_s1, mut r1) = dial(&b, &tok(), "gh");
        assert_eq!(line(&mut r1).unwrap()["ok"], json!(true));
        let (_s2, mut r2) = dial(&b, &tok(), "docs");
        assert_eq!(line(&mut r2).unwrap()["ok"], json!(true));
        assert_eq!(b.open_streams(), 2);
        // docs goes; gh stays as it was: only docs' stream closes.
        b.set_entries(vec![gh.clone()]);
        assert_eq!(line(&mut r2), None);
        assert_eq!(b.open_streams(), 1);
        let (_s, mut r) = dial(&b, &tok(), "docs");
        assert_eq!(line(&mut r).unwrap()["ok"], json!(false));
        // gh's tools change: its stream closes too.
        b.set_entries(vec![sh_entry("gh", SERVER, &["echo"])]);
        assert_eq!(line(&mut r1), None);
        assert_eq!(b.names(), ["gh"]);
    }

    #[test]
    fn curl_config_keeps_secrets_off_argv_and_quotes() {
        let mut h = BTreeMap::new();
        h.insert("Authorization".to_string(), "Bearer a\"b\\c".to_string());
        let c = curl_config("https://x/mcp", &h, Some("sid1"), Path::new("/d/h")).unwrap();
        assert!(
            c.contains(r#"header = "Authorization: Bearer a\"b\\c""#),
            "{c}"
        );
        assert!(c.contains(r#"header = "Mcp-Session-Id: sid1""#));
        assert!(c.contains(r#"url = "https://x/mcp""#));
        h.insert("X".into(), "a\nurl = evil".into());
        assert!(curl_config("https://x", &h, None, Path::new("/d")).is_err());
    }

    #[test]
    fn http_bodies_and_session_headers_parse() {
        assert_eq!(parse_http_body(r#"{"id":1}"#), [json!({"id":1})]);
        assert_eq!(parse_http_body(r#"[{"id":1},{"id":2}]"#).len(), 2);
        let sse = "event: message\ndata: {\"id\":1}\n\ndata: {\"id\":2}\n\n";
        assert_eq!(parse_http_body(sse), [json!({"id":1}), json!({"id":2})]);
        assert!(parse_http_body("").is_empty());
        let h = "HTTP/1.1 200 OK\r\nmcp-session-id: abc\r\n\r\n";
        assert_eq!(session_header(h).as_deref(), Some("abc"));
        assert_eq!(session_header("HTTP/1.1 202\r\n"), None);
    }
}

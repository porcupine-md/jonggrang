//! Local MCP confirm: the user's own machine decides (docs/local-mcp.md,
//! "Confirm").
//!
//! For an entry with `confirm = true` the [`super::bridge`] holds every
//! `tools/call` and asks this [`Broker`] first. The broker lives in the
//! `jonggrang attach --remote` process for the whole attach and keeps the
//! grants in memory only, keyed on (entry, tool): nothing the server sends
//! (agent, task, grant files) can make a call pass unasked. What the server
//! reports about the caller is only shown in the prompt.
//!
//! The prompt runs in the local candi client. It reaches the broker through
//! a private unix socket (0600, in a 0700 dir on this machine, never
//! forwarded) named in its environment ([`SOCKET_ENV`], [`TOKEN_ENV`]).
//! Newline-delimited JSON: the client sends `{"token":…}`; the broker sends
//! `{"op":"ask","id","server","tool","agent","task","args","secs"}` for every
//! pending request and `{"op":"gone","id"}` once one is decided, timed out
//! or its stream closed; the client answers
//! `{"op":"answer","id","answer":"once"|"tool10m"|"detach"|"deny"}`.
//! No answer within [`CONFIRM_SECS`] denies, focused client or not.
use super::wire;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long a held call waits for the user.
pub const CONFIRM_SECS: u64 = 60;

/// How long "allow this tool for 10 minutes" lasts.
pub const TOOL_GRANT: Duration = Duration::from_secs(600);

/// The client's env var with the broker socket's path.
pub const SOCKET_ENV: &str = "JG_LOCAL_MCP_CONFIRM";
/// The client's env var with the broker socket's token.
pub const TOKEN_ENV: &str = "JG_LOCAL_MCP_CONFIRM_TOKEN";

/// What the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Once,
    /// Allow this (entry, tool) for [`TOOL_GRANT`].
    Tool10m,
    /// Allow this (entry, tool) until detach.
    Detach,
    Deny,
}

impl Answer {
    pub fn parse(s: &str) -> Answer {
        match s {
            "once" => Answer::Once,
            "tool10m" => Answer::Tool10m,
            "detach" => Answer::Detach,
            _ => Answer::Deny,
        }
    }
}

/// One held call, as shown to the user. `agent` and `task` are what the
/// server reported: shown, never used for the decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub server: String,
    pub tool: String,
    pub agent: Option<String>,
    pub task: Option<String>,
    /// Short redacted argument summary.
    pub args: String,
}

/// Why a held call did not go ahead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Denied,
    TimedOut,
    /// The stream closed while waiting.
    Gone,
}

struct Pending {
    req: Request,
    deadline: Instant,
    answer: Option<Answer>,
}

#[derive(Default)]
struct State {
    pending: BTreeMap<u64, Pending>,
    /// (entry, tool) → until (`None`: until detach).
    grants: HashMap<(String, String), Option<Instant>>,
    clients: Vec<UnixStream>,
}

struct Inner {
    state: Mutex<State>,
    cond: Condvar,
    next: AtomicU64,
    timeout: Duration,
    token: String,
}

/// The local confirm authority for one attach. Dropping it stops its
/// client socket and removes its dir.
pub struct Broker {
    inner: Arc<Inner>,
    dir: PathBuf,
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    accept: Option<std::thread::JoinHandle<()>>,
}

impl Broker {
    /// A broker whose client socket lives in a fresh 0700 dir under `base`.
    pub fn start(base: &Path) -> std::io::Result<Arc<Broker>> {
        Self::start_with(base, Duration::from_secs(CONFIRM_SECS))
    }

    pub fn start_with(base: &Path, timeout: Duration) -> std::io::Result<Arc<Broker>> {
        let dir = base.join(format!("confirm-{}", wire::random_hex(8)?));
        wire::private_dir(&dir)?;
        let socket = dir.join("c");
        let listener = UnixListener::bind(&socket)?;
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
        }
        listener.set_nonblocking(true)?;
        let inner = Arc::new(Inner {
            state: Mutex::new(State::default()),
            cond: Condvar::new(),
            next: AtomicU64::new(1),
            timeout,
            token: wire::new_token()?,
        });
        let stop = Arc::new(AtomicBool::new(false));
        let (i, s) = (Arc::clone(&inner), Arc::clone(&stop));
        let accept = std::thread::spawn(move || accept_loop(listener, i, s));
        Ok(Arc::new(Broker {
            inner,
            dir,
            socket,
            stop,
            accept: Some(accept),
        }))
    }

    /// The env vars the local client needs to reach this broker.
    pub fn client_env(&self) -> Vec<(String, String)> {
        vec![
            (
                SOCKET_ENV.to_string(),
                self.socket.to_string_lossy().into_owned(),
            ),
            (TOKEN_ENV.to_string(), self.inner.token.clone()),
        ]
    }

    #[cfg(test)]
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    #[cfg(test)]
    pub fn token(&self) -> &str {
        &self.inner.token
    }

    /// Requests waiting for an answer now.
    #[cfg(test)]
    pub fn pending(&self) -> Vec<(u64, Request)> {
        let st = self.inner.state.lock().unwrap();
        st.pending
            .iter()
            .map(|(id, p)| (*id, p.req.clone()))
            .collect()
    }

    /// Answer `id` as the client would.
    #[cfg(test)]
    pub fn answer(&self, id: u64, a: Answer) {
        answer(&self.inner, id, a);
    }

    /// Drop every grant of `server` (its entry changed or went away).
    pub fn forget(&self, server: &str) {
        let mut st = self.inner.state.lock().unwrap();
        st.grants.retain(|(s, _), _| s != server);
    }

    /// Hold the call until the user allows it. `closed`: set when the
    /// stream it came on has closed (the request is withdrawn).
    pub fn ask(&self, req: Request, closed: &AtomicBool) -> Result<Answer, Refusal> {
        let key = (req.server.clone(), req.tool.clone());
        let now = Instant::now();
        let mut st = self.inner.state.lock().unwrap();
        match st.grants.get(&key) {
            Some(None) => return Ok(Answer::Detach),
            Some(Some(until)) if *until > now => return Ok(Answer::Tool10m),
            Some(Some(_)) => {
                st.grants.remove(&key);
            }
            None => {}
        }
        let id = self.inner.next.fetch_add(1, Ordering::SeqCst);
        let deadline = now + self.inner.timeout;
        let line = ask_line(id, &req, deadline);
        st.pending.insert(
            id,
            Pending {
                req,
                deadline,
                answer: None,
            },
        );
        broadcast(&mut st, &line);
        let out = loop {
            if let Some(a) = st.pending.get(&id).and_then(|p| p.answer) {
                break if a == Answer::Deny {
                    Err(Refusal::Denied)
                } else {
                    Ok(a)
                };
            }
            if closed.load(Ordering::SeqCst) {
                break Err(Refusal::Gone);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Err(Refusal::TimedOut);
            }
            let wait = left.min(Duration::from_millis(100));
            st = self.inner.cond.wait_timeout(st, wait).unwrap().0;
        };
        st.pending.remove(&id);
        broadcast(&mut st, &format!("{}\n", json!({"op": "gone", "id": id})));
        out
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.accept.take() {
            let _ = t.join();
        }
        let mut st = self.inner.state.lock().unwrap();
        for c in st.clients.drain(..) {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
        drop(st);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ask_line(id: u64, req: &Request, deadline: Instant) -> String {
    let secs = deadline.saturating_duration_since(Instant::now()).as_secs();
    format!(
        "{}\n",
        json!({
            "op": "ask",
            "id": id,
            "server": req.server,
            "tool": req.tool,
            "agent": req.agent,
            "task": req.task,
            "args": req.args,
            "secs": secs,
        })
    )
}

/// Send `line` to every client; drop the ones that broke.
fn broadcast(st: &mut State, line: &str) {
    st.clients
        .retain(|mut c| c.write_all(line.as_bytes()).is_ok());
}

fn answer(inner: &Inner, id: u64, a: Answer) {
    let mut st = inner.state.lock().unwrap();
    let Some(p) = st.pending.get_mut(&id) else {
        return;
    };
    if p.answer.is_some() {
        return;
    }
    p.answer = Some(a);
    let key = (p.req.server.clone(), p.req.tool.clone());
    match a {
        Answer::Tool10m => {
            st.grants.insert(key, Some(Instant::now() + TOOL_GRANT));
        }
        Answer::Detach => {
            st.grants.insert(key, None);
        }
        Answer::Once | Answer::Deny => {}
    }
    inner.cond.notify_all();
}

fn accept_loop(listener: UnixListener, inner: Arc<Inner>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((s, _)) => {
                let inner = Arc::clone(&inner);
                std::thread::spawn(move || client(s, &inner));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// One client: token, then every pending request, then its answers.
fn client(s: UnixStream, inner: &Inner) {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(read) = s.try_clone() else {
        return;
    };
    let mut r = BufReader::new(read);
    let Some(hello) = wire::read_line_max(&mut r, wire::MAX_HANDSHAKE) else {
        return;
    };
    let v: Value = serde_json::from_str(&hello).unwrap_or(Value::Null);
    if !wire::same_token(v["token"].as_str().unwrap_or_default(), &inner.token) {
        return;
    }
    let _ = s.set_read_timeout(None);
    {
        let mut st = inner.state.lock().unwrap();
        let mut w = &s;
        for (id, p) in &st.pending {
            if p.answer.is_none()
                && w.write_all(ask_line(*id, &p.req, p.deadline).as_bytes())
                    .is_err()
            {
                return;
            }
        }
        if let Ok(c) = s.try_clone() {
            st.clients.push(c);
        }
    }
    while let Some(line) = wire::read_line_max(&mut r, wire::MAX_HANDSHAKE) {
        let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if v["op"] == "answer" {
            if let Some(id) = v["id"].as_u64() {
                answer(
                    inner,
                    id,
                    Answer::parse(v["answer"].as_str().unwrap_or_default()),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    pub(crate) fn req(tool: &str) -> Request {
        Request {
            server: "chrome".into(),
            tool: tool.into(),
            agent: Some("worker-2".into()),
            task: Some("t1".into()),
            args: r#"{"url":"https://x"}"#.into(),
        }
    }

    fn wait_pending(b: &Broker, n: usize) -> Vec<(u64, Request)> {
        for _ in 0..200 {
            let p = b.pending();
            if p.len() == n {
                return p;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never {n} pending");
    }

    #[test]
    fn grants_are_local_and_keyed_on_entry_and_tool() {
        let d = tempfile::tempdir().unwrap();
        let b = Broker::start_with(d.path(), Duration::from_secs(5)).unwrap();
        let no = AtomicBool::new(false);
        // Once: asked again next time.
        let b2 = Arc::clone(&b);
        let t = std::thread::spawn(move || b2.ask(req("navigate"), &AtomicBool::new(false)));
        let p = wait_pending(&b, 1);
        assert_eq!(p[0].1.agent.as_deref(), Some("worker-2"));
        b.answer(p[0].0, Answer::Once);
        assert_eq!(t.join().unwrap(), Ok(Answer::Once));
        // Until detach: no more asking for that tool, still for another.
        let b2 = Arc::clone(&b);
        let t = std::thread::spawn(move || b2.ask(req("navigate"), &AtomicBool::new(false)));
        let p = wait_pending(&b, 1);
        b.answer(p[0].0, Answer::Detach);
        assert_eq!(t.join().unwrap(), Ok(Answer::Detach));
        assert_eq!(b.ask(req("navigate"), &no), Ok(Answer::Detach));
        let mut other = req("navigate");
        other.agent = Some("someone-else".into());
        other.task = None;
        assert_eq!(
            b.ask(other, &no),
            Ok(Answer::Detach),
            "agent/task do not matter"
        );
        let b2 = Arc::clone(&b);
        let t = std::thread::spawn(move || b2.ask(req("click"), &AtomicBool::new(false)));
        let p = wait_pending(&b, 1);
        b.answer(p[0].0, Answer::Deny);
        assert_eq!(t.join().unwrap(), Err(Refusal::Denied));
        b.forget("chrome");
        let quick = Broker::start_with(d.path(), Duration::from_millis(150)).unwrap();
        assert_eq!(quick.ask(req("navigate"), &no), Err(Refusal::TimedOut));
    }

    #[test]
    fn closed_stream_withdraws_the_request() {
        let d = tempfile::tempdir().unwrap();
        let b = Broker::start_with(d.path(), Duration::from_secs(5)).unwrap();
        let closed = Arc::new(AtomicBool::new(false));
        let (b2, c2) = (Arc::clone(&b), Arc::clone(&closed));
        let t = std::thread::spawn(move || b2.ask(req("navigate"), &c2));
        wait_pending(&b, 1);
        closed.store(true, Ordering::SeqCst);
        assert_eq!(t.join().unwrap(), Err(Refusal::Gone));
        assert!(b.pending().is_empty());
    }

    #[test]
    fn client_socket_gets_asks_and_answers() {
        let d = tempfile::tempdir().unwrap();
        let b = Broker::start_with(d.path(), Duration::from_secs(5)).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(b.socket()).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o600);
        // Wrong token: closed, sees nothing.
        let mut bad = UnixStream::connect(b.socket()).unwrap();
        // Before the write: once the broker closes it, macOS refuses
        // setsockopt on the socket (EINVAL).
        bad.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        bad.write_all(format!("{}\n", json!({"token": "cd".repeat(32)})).as_bytes())
            .unwrap();
        // A request pending before the client connects is sent on connect.
        let b2 = Arc::clone(&b);
        let t = std::thread::spawn(move || b2.ask(req("navigate"), &AtomicBool::new(false)));
        wait_pending(&b, 1);
        let mut c = UnixStream::connect(b.socket()).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(format!("{}\n", json!({"token": b.token()})).as_bytes())
            .unwrap();
        let mut r = BufReader::new(c.try_clone().unwrap());
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        let v: Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["op"], "ask");
        assert_eq!(v["tool"], "navigate");
        assert_eq!(v["task"], "t1");
        assert!(v["secs"].as_u64().unwrap() <= 5);
        c.write_all(
            format!(
                "{}\n",
                json!({"op":"answer","id":v["id"],"answer":"tool10m"})
            )
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(t.join().unwrap(), Ok(Answer::Tool10m));
        l.clear();
        r.read_line(&mut l).unwrap();
        let v2: Value = serde_json::from_str(&l).unwrap();
        assert_eq!((v2["op"].as_str(), &v2["id"]), (Some("gone"), &v["id"]));
        let mut l = String::new();
        assert_eq!(BufReader::new(bad).read_line(&mut l).unwrap_or(0), 0);
    }
}

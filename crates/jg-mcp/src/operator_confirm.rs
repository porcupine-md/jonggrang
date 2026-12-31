//! Operator confirm (docs/operator-mcp.md, "Confirm"): in control mode a
//! risky operator action waits for the user's answer in candi.
//!
//! The [`Broker`] speaks the local MCP confirm protocol
//! (crates/jg-cli/src/localmcp/confirm.rs) so candi's confirm overlay
//! (candi/src/client/shell/local_mcp_confirm.rs) shows it. It listens in a
//! fresh private dir under the session's data dir:
//! `<dir of candi.sock>/operator-confirm/<pid>-<hex>/` (0700) holding the
//! socket `c` and the token file `token` (both 0600). Every candi client
//! attached to that session scans the dir and connects. Asks carry
//! `"kind":"operator"`, the operator client's name as `agent` and the
//! reason as `why`. Answers: `once`, `detach` (this kind of action for this
//! operator connection, kept in memory by [`crate::operator::Operator`],
//! never persisted), anything else denies.
//!
//! No client connected (after [`ATTACH_GRACE`] for clients to find a new
//! broker) denies at once; no answer within the timeout denies.
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The brokers' dir name next to the session's `candi.sock`.
pub const DIR: &str = "operator-confirm";
/// Default wait for the user's answer (`operator.confirm_timeout`).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a new broker waits for candi clients to find it (they scan
/// every second) before "nobody attached" holds.
pub const ATTACH_GRACE: Duration = Duration::from_millis(2500);
/// Longest line read from a client.
const MAX_LINE: usize = 4096;

/// One action waiting for the user, as shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ask {
    /// The operator MCP client (its `initialize` clientInfo name).
    pub client: String,
    pub tool: String,
    /// Why it needs a confirm.
    pub why: String,
    /// Short redacted argument summary. Shown to the attached candi
    /// clients only, never written to the host event log.
    pub args: String,
    /// Canonical project roots the ask is about (its target project, else
    /// the asking operator's allowlist); empty = the whole session. The host
    /// log records it so `events_wait` shows the ask only to operators whose
    /// scope overlaps.
    pub scope: Vec<String>,
    /// The target pane id, when the tool has one (a safe summary: no text).
    pub pane: Option<String>,
    /// The confirm id the operator already told its client
    /// (`notifications/jonggrang/confirm_pending`); the host log's
    /// `host.confirm_pending` / `host.confirm_resolved` use it. `None`: the
    /// broker makes one.
    pub id: Option<String>,
}

/// The outcome of one confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Allow this call.
    Once,
    /// Allow this kind of action for the rest of this operator connection.
    Kind,
    Denied,
    TimedOut,
    /// No candi client attached to the session to answer.
    Nobody,
}

impl Verdict {
    pub fn allows(self) -> bool {
        matches!(self, Verdict::Once | Verdict::Kind)
    }

    /// The event-log outcome.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Once => "confirmed",
            Verdict::Kind => "confirmed_kind",
            Verdict::Denied => "denied",
            Verdict::TimedOut => "timed_out",
            Verdict::Nobody => "no_confirmer",
        }
    }

    /// The tool result of a refusal.
    pub fn refusal(self, tool: &str, timeout: Duration) -> String {
        match self {
            Verdict::Denied => format!("{tool} denied by the user in candi"),
            Verdict::TimedOut => format!(
                "{tool} denied: timed out after {}s waiting for the user's confirm in candi",
                timeout.as_secs()
            ),
            Verdict::Nobody => format!(
                "{tool} denied: nobody attached to confirm (no candi client is attached to \
                 the operator's session; ask the user to attach, or to run it themselves)"
            ),
            Verdict::Once | Verdict::Kind => format!("{tool} allowed"),
        }
    }
}

/// Asks the user (tests replace it).
pub type ConfirmFn<'a> = &'a dyn Fn(&Ask) -> Verdict;

struct Pending {
    line: String,
    answer: Option<String>,
}

#[derive(Default)]
struct State {
    pending: BTreeMap<u64, Pending>,
    /// Authenticated clients, by connection id.
    clients: Vec<(u64, UnixStream)>,
}

struct Inner {
    state: Mutex<State>,
    cond: Condvar,
    next: AtomicU64,
    token: String,
}

/// The confirm broker of one operator server. Dropping it removes its dir.
pub struct Broker {
    inner: Arc<Inner>,
    dir: PathBuf,
    /// The session's host event log (`events_wait` host.confirm_*).
    log: PathBuf,
    timeout: Duration,
    born: Instant,
    stop: Arc<AtomicBool>,
    accept: Option<std::thread::JoinHandle<()>>,
}

/// `<dir of session's candi.sock>/operator-confirm`, as candi's client
/// computes it (`session::active_api_socket_path`).
pub fn session_dir(session: &str) -> Option<PathBuf> {
    let socket = if session == "default" {
        jg_runtime::sessions_dir()?.parent()?.join("candi.sock")
    } else if jg_runtime::valid_session_name(session) {
        jg_runtime::sessions_dir()?.join(session).join("candi.sock")
    } else {
        return None;
    };
    socket.parent().map(|d| d.join(DIR))
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

pub(crate) fn random_hex(bytes: usize) -> std::io::Result<String> {
    let mut b = vec![0u8; bytes];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Remove sibling broker dirs whose process is gone (Linux: `/proc`).
fn sweep_stale(base: &Path) {
    if !Path::new("/proc/self").exists() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.split('-').next().and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        if !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

impl Broker {
    /// A broker in a fresh private dir under `base` (the session's
    /// [`session_dir`]).
    pub fn start(base: &Path, timeout: Duration) -> std::io::Result<Broker> {
        private_dir(base)?;
        sweep_stale(base);
        let dir = base.join(format!("{}-{}", std::process::id(), random_hex(6)?));
        private_dir(&dir)?;
        let token = random_hex(32)?;
        let socket = dir.join("c");
        let listener = UnixListener::bind(&socket)?;
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(dir.join("token"))?;
            writeln!(f, "{token}")?;
        }
        listener.set_nonblocking(true)?;
        let inner = Arc::new(Inner {
            state: Mutex::new(State::default()),
            cond: Condvar::new(),
            next: AtomicU64::new(1),
            token,
        });
        let stop = Arc::new(AtomicBool::new(false));
        let (i, s) = (Arc::clone(&inner), Arc::clone(&stop));
        let accept = std::thread::spawn(move || accept_loop(listener, i, s));
        Ok(Broker {
            inner,
            log: base.join(crate::operator_events::HOST_LOG),
            dir,
            timeout,
            born: Instant::now(),
            stop,
            accept: Some(accept),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Candi clients connected now.
    pub fn clients(&self) -> usize {
        self.inner.state.lock().unwrap().clients.len()
    }

    /// Hold `ask` until the user answers, the timeout passes, or nobody is
    /// attached to answer.
    pub fn ask(&self, ask: &Ask) -> Verdict {
        let mut st = self.inner.state.lock().unwrap();
        // A new broker gives clients a moment to find it.
        while st.clients.is_empty() {
            let left = (self.born + ATTACH_GRACE).saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Verdict::Nobody;
            }
            st = self
                .inner
                .cond
                .wait_timeout(st, left.min(Duration::from_millis(100)))
                .unwrap()
                .0;
        }
        let id = self.inner.next.fetch_add(1, Ordering::SeqCst);
        let deadline = Instant::now() + self.timeout;
        let line = format!(
            "{}\n",
            json!({
                "op": "ask",
                "id": id,
                "kind": "operator",
                "server": "operator",
                "tool": ask.tool,
                "agent": ask.client,
                "task": Value::Null,
                "why": ask.why,
                "args": ask.args,
                "secs": self.timeout.as_secs(),
            })
        );
        st.pending.insert(
            id,
            Pending {
                line: line.clone(),
                answer: None,
            },
        );
        broadcast(&mut st, &line);
        // Other operator connections see it in events_wait.
        // The broker's dir name (`<pid>-<hex>`) keeps ids unique per session.
        let host_id = ask.id.clone().unwrap_or_else(|| {
            format!(
                "{}-{id}",
                self.dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("op")
            )
        });
        crate::operator_events::host_emit(
            &self.log,
            "confirm_pending",
            pending_data(&host_id, ask, self.timeout.as_secs()),
        );
        let verdict = loop {
            if let Some(a) = st.pending.get(&id).and_then(|p| p.answer.clone()) {
                break match a.as_str() {
                    "once" => Verdict::Once,
                    "detach" => Verdict::Kind,
                    _ => Verdict::Denied,
                };
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Verdict::TimedOut;
            }
            st = self
                .inner
                .cond
                .wait_timeout(st, left.min(Duration::from_millis(100)))
                .unwrap()
                .0;
        };
        st.pending.remove(&id);
        broadcast(&mut st, &format!("{}\n", json!({"op": "gone", "id": id})));
        crate::operator_events::host_emit(
            &self.log,
            "confirm_resolved",
            json!({"id": host_id, "tool": ask.tool, "outcome": verdict.as_str(),
                   "scope": {"projects": ask.scope}}),
        );
        verdict
    }
}

/// The host log data of a pending confirm: no `args`, which can carry the
/// text typed into a shell; the target pane id at most, and the scope that
/// decides which operators see it.
pub(crate) fn pending_data(host_id: &str, ask: &Ask, secs: u64) -> Value {
    let mut data = json!({"id": host_id, "client": ask.client, "tool": ask.tool,
                          "why": ask.why, "secs": secs,
                          "scope": {"projects": ask.scope}});
    if let Some(p) = &ask.pane {
        data["pane"] = json!(p);
    }
    data
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.accept.take() {
            let _ = t.join();
        }
        let mut st = self.inner.state.lock().unwrap();
        for (_, c) in st.clients.drain(..) {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
        drop(st);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn broadcast(st: &mut State, line: &str) {
    st.clients
        .retain(|(_, c)| (&*c).write_all(line.as_bytes()).is_ok());
}

fn accept_loop(listener: UnixListener, inner: Arc<Inner>, stop: Arc<AtomicBool>) {
    let conn = AtomicU64::new(1);
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((s, _)) => {
                let inner = Arc::clone(&inner);
                let id = conn.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || client(s, id, &inner));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn read_line(r: &mut impl BufRead) -> Option<String> {
    let mut buf = Vec::new();
    let n = r.take(MAX_LINE as u64).read_until(b'\n', &mut buf).ok()?;
    if n == 0 || (n == MAX_LINE && !buf.ends_with(b"\n")) {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// One client: token, then every pending ask, then its answers.
fn client(s: UnixStream, conn: u64, inner: &Inner) {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(read) = s.try_clone() else {
        return;
    };
    let mut r = BufReader::new(read);
    let Some(hello) = read_line(&mut r) else {
        return;
    };
    let v: Value = serde_json::from_str(&hello).unwrap_or(Value::Null);
    if !same_token(v["token"].as_str().unwrap_or_default(), &inner.token) {
        return;
    }
    let _ = s.set_read_timeout(None);
    {
        let mut st = inner.state.lock().unwrap();
        for p in st.pending.values() {
            if p.answer.is_none() && (&s).write_all(p.line.as_bytes()).is_err() {
                return;
            }
        }
        if let Ok(c) = s.try_clone() {
            st.clients.push((conn, c));
        }
        inner.cond.notify_all();
    }
    while let Some(line) = read_line(&mut r) {
        let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if v["op"] != "answer" {
            continue;
        }
        let Some(id) = v["id"].as_u64() else {
            continue;
        };
        let mut st = inner.state.lock().unwrap();
        if let Some(p) = st.pending.get_mut(&id) {
            if p.answer.is_none() {
                p.answer = Some(v["answer"].as_str().unwrap_or("deny").to_string());
                inner.cond.notify_all();
            }
        }
    }
    let mut st = inner.state.lock().unwrap();
    st.clients.retain(|(c, _)| *c != conn);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask() -> Ask {
        Ask {
            client: "hermes".into(),
            tool: "team_down".into(),
            why: "stops a team".into(),
            args: r#"{"project":"app","text":"export TOKEN=s3cret"}"#.into(),
            scope: vec!["/p/app".into()],
            pane: Some("w1-1".into()),
            id: None,
        }
    }

    /// A candi client stand-in: connect with the token file, read the asks,
    /// answer each with `answer`.
    fn fake_client(dir: &Path, answer: &'static str) -> std::thread::JoinHandle<Vec<Value>> {
        let token = std::fs::read_to_string(dir.join("token")).unwrap();
        let c = UnixStream::connect(dir.join("c")).unwrap();
        (&c).write_all(format!("{}\n", json!({"token": token.trim()})).as_bytes())
            .unwrap();
        std::thread::spawn(move || {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut seen = Vec::new();
            while let Some(l) = read_line(&mut r) {
                let v: Value = serde_json::from_str(&l).unwrap();
                seen.push(v.clone());
                if v["op"] == "gone" {
                    break;
                }
                if !answer.is_empty() {
                    let a = json!({"op": "answer", "id": v["id"], "answer": answer});
                    (&c).write_all(format!("{a}\n").as_bytes()).unwrap();
                }
            }
            seen
        })
    }

    fn wait_clients(b: &Broker, n: usize) {
        for _ in 0..300 {
            if b.clients() == n {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never {n} clients");
    }

    #[test]
    fn dir_and_token_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let b = Broker::start(&d.path().join(DIR), Duration::from_secs(1)).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(b.dir()), 0o700);
        assert_eq!(mode(&b.dir().join("token")), 0o600);
        assert_eq!(mode(&b.dir().join("c")), 0o600);
        let dir = b.dir().to_path_buf();
        drop(b);
        assert!(!dir.exists(), "dropped broker removes its dir");
    }

    #[test]
    fn answers_once_kind_and_deny() {
        let d = tempfile::tempdir().unwrap();
        for (answer, want) in [
            ("once", Verdict::Once),
            ("detach", Verdict::Kind),
            ("deny", Verdict::Denied),
            ("tool10m", Verdict::Denied),
        ] {
            let b = Broker::start(&d.path().join(DIR), Duration::from_secs(10)).unwrap();
            let t = fake_client(b.dir(), answer);
            wait_clients(&b, 1);
            assert_eq!(b.ask(&ask()), want, "{answer}");
            let seen = t.join().unwrap();
            assert!(seen.iter().any(|v| v["op"] == "ask"
                && v["kind"] == "operator"
                && v["agent"] == "hermes"
                && v["tool"] == "team_down"
                && v["why"] == "stops a team"));
        }
        // Each confirm is in the session's host log: pending, then resolved
        // with the same id (events_wait host.confirm_*).
        let log =
            std::fs::read_to_string(d.path().join(DIR).join(crate::operator_events::HOST_LOG))
                .unwrap();
        let lines: Vec<Value> = log
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 8, "{log}");
        assert_eq!(lines[0]["kind"], "host.confirm_pending");
        assert_eq!(lines[0]["tool"], "team_down");
        assert_eq!(lines[0]["client"], "hermes");
        // Never the arguments (pane_send text); the pane id and scope only.
        assert!(lines[0].get("args").is_none(), "{log}");
        assert!(!log.contains("s3cret"), "{log}");
        assert_eq!(lines[0]["pane"], "w1-1");
        assert_eq!(lines[0]["scope"]["projects"], json!(["/p/app"]));
        assert_eq!(lines[1]["scope"]["projects"], json!(["/p/app"]));
        assert_eq!(lines[1]["kind"], "host.confirm_resolved");
        assert_eq!(lines[1]["id"], lines[0]["id"]);
        assert_eq!(lines[1]["outcome"], "confirmed");
        assert_eq!(lines[3]["outcome"], "confirmed_kind");
        assert_eq!(lines[5]["outcome"], "denied");
        assert_ne!(lines[2]["id"], lines[0]["id"]);
    }

    #[test]
    fn timeout_denies() {
        let d = tempfile::tempdir().unwrap();
        let b = Broker::start(&d.path().join(DIR), Duration::from_millis(300)).unwrap();
        let _t = fake_client(b.dir(), "");
        wait_clients(&b, 1);
        let at = Instant::now();
        assert_eq!(b.ask(&ask()), Verdict::TimedOut);
        assert!(at.elapsed() >= Duration::from_millis(300));
        assert!(Verdict::TimedOut
            .refusal("team_down", b.timeout())
            .contains("timed out"));
    }

    #[test]
    fn nobody_attached_denies_after_the_grace() {
        let d = tempfile::tempdir().unwrap();
        let b = Broker::start(&d.path().join(DIR), Duration::from_secs(60)).unwrap();
        let at = Instant::now();
        assert_eq!(b.ask(&ask()), Verdict::Nobody);
        assert!(at.elapsed() < Duration::from_secs(5));
        // Past the grace it answers at once.
        let at = Instant::now();
        assert_eq!(b.ask(&ask()), Verdict::Nobody);
        assert!(at.elapsed() < Duration::from_millis(200));
        assert!(Verdict::Nobody
            .refusal("team_down", b.timeout())
            .contains("nobody attached to confirm"));
        // A wrong token is not a client.
        let c = UnixStream::connect(b.dir().join("c")).unwrap();
        (&c).write_all(b"{\"token\":\"nope\"}\n").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(b.clients(), 0);
    }

    #[test]
    fn stale_sibling_dirs_are_swept() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join(DIR);
        std::fs::create_dir_all(base.join("999999999-dead")).unwrap();
        let _b = Broker::start(&base, Duration::from_secs(1)).unwrap();
        if Path::new("/proc/self").exists() {
            assert!(!base.join("999999999-dead").exists());
        }
    }
}

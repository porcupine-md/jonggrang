//! Local MCP forwarding for `jonggrang attach --remote` (docs/local-mcp.md).
//!
//! Only when the local registry ([`store::default_path`]) has entries: the
//! attach starts the [`Bridge`] for the entries forwarded to this machine
//! and session, opens its own ssh master (`-M -S <dir>/c`), registers the
//! names and tool allowlists on the server (`jonggrang mcp-forward
//! register`, the token on stdin) and adds the reverse unix-socket forward
//! (`-O forward -R <remote>:<local>`). A watcher re-reads the registry every
//! second and re-registers when the forwarded set changes. On detach
//! ([`Forwarding`]'s drop), and before an attach ended by SIGINT, SIGTERM
//! or SIGHUP exits ([`cleanup`], candi's termination hook): unregister
//! (bounded), close the master, stop the bridge, remove the attach's dir.
//!
//! Everything local lives in one private dir per attach,
//! `<runtime dir>/<random>/`: the ssh control socket `c`, the bridge's and
//! the confirm broker's dirs, and `owner` (pid, process start, target). A
//! later attach removes the dirs whose owner is gone ([`sweep_stale`]): a
//! SIGKILL leaves no other trace behind.
//!
//! Commands, env values, headers and the token never appear on an ssh argv:
//! the server only ever sees names and tool names there.
use crate::localmcp::bridge::Bridge;
use crate::localmcp::confirm::Broker;
use crate::localmcp::store::{self, Entry, Registry};
use crate::localmcp::wire;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a failed register (the remote binary not installed yet) is
/// retried in the background.
const RETRY_FOR: Duration = Duration::from_secs(120);

/// What one registration forwards.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Sorted.
    pub names: Vec<String>,
    /// Non-empty allowlists only.
    pub tools: BTreeMap<String, Vec<String>>,
    pub confirm: Vec<String>,
    /// The full entries, for the local bridge only.
    pub entries: Vec<Entry>,
    /// Each name's tool list, asked through the bridge at register time
    /// ([`list_all`]) and cut down by [`wire::cacheable_tools`]; sent on
    /// register's stdin (never argv) for the server to cache.
    pub listed: BTreeMap<String, Vec<serde_json::Value>>,
}

/// The entries of `reg` forwarded to `session` on the machine labelled
/// `machine`.
pub fn plan(reg: &Registry, machine: Option<&str>, session: &str) -> Plan {
    let mut entries: Vec<Entry> = reg.forwarded(machine, session).cloned().collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Plan {
        names: entries.iter().map(|e| e.name.clone()).collect(),
        tools: entries
            .iter()
            .filter(|e| !e.tools.is_empty())
            .map(|e| (e.name.clone(), e.tools.clone()))
            .collect(),
        confirm: entries
            .iter()
            .filter(|e| e.confirm)
            .map(|e| e.name.clone())
            .collect(),
        entries,
        listed: BTreeMap::new(),
    }
}

/// How long listing one server's tools at register time may take.
const LIST_FOR: Duration = Duration::from_secs(5);

/// The tool lists of `plan`'s servers, asked through the bridge on
/// `socket` at once (each within [`LIST_FOR`]). A server that does not
/// answer is left out: the server keeps its earlier list.
fn list_all(socket: &Path, token: &str, plan: &Plan) -> BTreeMap<String, Vec<serde_json::Value>> {
    let threads: Vec<_> = plan
        .entries
        .iter()
        .map(|e| {
            let (socket, token, name) = (socket.to_path_buf(), token.to_string(), e.name.clone());
            let tools = e.tools.clone();
            std::thread::spawn(move || {
                let l = crate::localmcp::bridge::list_tools(&socket, &token, &name, LIST_FOR)?;
                Some((name, wire::cacheable_tools(&l, &tools)))
            })
        })
        .collect();
    threads
        .into_iter()
        .filter_map(|t| t.join().ok().flatten())
        .collect()
}

/// The label of the saved machine whose target is `target`, from
/// `jonggrang machine list --json` output.
pub fn machine_label(list_json: &str, target: &str) -> Option<String> {
    let rows: Vec<serde_json::Value> = serde_json::from_str(list_json).ok()?;
    rows.iter()
        .find(|r| r["target"].as_str() == Some(target))
        .and_then(|r| r["label"].as_str())
        .map(str::to_string)
}

/// The arguments after `jonggrang mcp-forward register`: names and tool
/// names only.
pub fn register_args(session: &str, plan: &Plan) -> Vec<String> {
    let mut a = vec!["--session".to_string(), session.to_string()];
    if !plan.names.is_empty() {
        a.extend(["--names".to_string(), plan.names.join(",")]);
    }
    for (n, t) in &plan.tools {
        a.extend(["--tools".to_string(), format!("{n}={}", t.join(","))]);
    }
    if !plan.confirm.is_empty() {
        a.extend(["--confirm".to_string(), plan.confirm.join(",")]);
    }
    a
}

/// The remote shell command for `mcp-forward register`: the installed
/// `~/.local/bin/jonggrang`, else the one on PATH.
pub fn register_script(session: &str, plan: &Plan) -> String {
    let q = crate::files::sh_quote;
    let mut s = String::from(
        "J=$HOME/.local/bin/jonggrang; [ -x \"$J\" ] || J=jonggrang; exec \"$J\" mcp-forward register",
    );
    for a in register_args(session, plan) {
        s.push(' ');
        s.push_str(&q(&a));
    }
    s
}

/// The remote shell command for `mcp-forward unregister`.
pub fn unregister_script(session: &str) -> String {
    format!(
        "J=$HOME/.local/bin/jonggrang; [ -x \"$J\" ] || J=jonggrang; exec \"$J\" mcp-forward unregister --session {}",
        crate::files::sh_quote(session)
    )
}

/// Why a register failed.
#[derive(Debug)]
pub enum RegisterError {
    /// No jonggrang on the server yet (exit 127): candi installs it.
    NotInstalled,
    Other(String),
}

/// The server side, over ssh (a fake in tests).
pub trait Remote: Send {
    /// Register `plan` for `session`; `Ok(socket)`: the server's socket
    /// path (`None` when nothing is forwarded).
    fn register(
        &mut self,
        session: &str,
        plan: &Plan,
        token: &str,
    ) -> Result<Option<String>, RegisterError>;
    fn unregister(&mut self, session: &str);
    fn forward(&mut self, remote: &str, local: &Path) -> anyhow::Result<()>;
    fn cancel(&mut self, remote: &str, local: &Path);
    fn exit(&mut self);
}

/// How long a detach waits for `mcp-forward unregister` (the network may
/// be gone).
const UNREGISTER_FOR: Duration = Duration::from_secs(5);
/// How long a detach waits for an `ssh -O` control command.
const CONTROL_FOR: Duration = Duration::from_secs(3);
/// How long a signal-time cleanup waits for the watcher to let go of the
/// live state before it only closes the master.
const LOCK_FOR: Duration = Duration::from_secs(2);

/// Run `cmd` quietly; `None` when it fails to start or outlives `limit`
/// (then it is killed).
fn run_bounded(mut cmd: Command, limit: Duration) -> Option<std::process::Output> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// [`Remote`] over the attach's own ssh master.
#[derive(Clone)]
pub struct Ssh {
    pub target: String,
    pub ctl: PathBuf,
}

impl Ssh {
    /// `ssh -f -N -M`: the master the rest goes through. May prompt.
    pub fn master_args(&self) -> Vec<OsString> {
        let mut a: Vec<OsString> = vec!["-f".into(), "-N".into(), "-M".into(), "-S".into()];
        a.push(self.ctl.clone().into());
        for o in [
            "ControlPersist=no",
            "StreamLocalBindUnlink=yes",
            "ExitOnForwardFailure=yes",
            "ForwardAgent=no",
            "ForwardX11=no",
        ] {
            a.push("-o".into());
            a.push(o.into());
        }
        a.push(self.target.clone().into());
        a
    }

    /// `ssh -S ctl -T target <script>`. Never prompts: with the master
    /// gone it fails instead of asking for a password.
    pub fn run_args(&self, script: &str) -> Vec<OsString> {
        vec![
            "-S".into(),
            self.ctl.clone().into(),
            "-o".into(),
            "ControlMaster=no".into(),
            "-o".into(),
            "BatchMode=yes".into(),
            "-T".into(),
            self.target.clone().into(),
            script.into(),
        ]
    }

    /// `ssh -S ctl -O <op> [-R remote:local] target`.
    pub fn control_args(&self, op: &str, forward: Option<(&str, &Path)>) -> Vec<OsString> {
        let mut a: Vec<OsString> =
            vec!["-S".into(), self.ctl.clone().into(), "-O".into(), op.into()];
        if let Some((remote, local)) = forward {
            a.push("-R".into());
            a.push(format!("{remote}:{}", local.display()).into());
        }
        a.push(self.target.clone().into());
        a
    }

    /// Start the master.
    pub fn start(&self) -> anyhow::Result<()> {
        let st = Command::new("ssh").args(self.master_args()).status()?;
        if !st.success() {
            anyhow::bail!("ssh exited with {st}");
        }
        Ok(())
    }

    fn quiet(&self, args: Vec<OsString>) -> anyhow::Result<std::process::Output> {
        Ok(Command::new("ssh")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()?)
    }

    /// [`Self::quiet`], killed after `limit`.
    fn bounded(&self, args: Vec<OsString>, limit: Duration) {
        let mut cmd = Command::new("ssh");
        cmd.args(args);
        let _ = run_bounded(cmd, limit);
    }
}

impl Remote for Ssh {
    fn register(
        &mut self,
        session: &str,
        plan: &Plan,
        token: &str,
    ) -> Result<Option<String>, RegisterError> {
        let other = |e: std::io::Error| RegisterError::Other(e.to_string());
        let mut child = Command::new("ssh")
            .args(self.run_args(&register_script(session, plan)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(other)?;
        if let Some(mut i) = child.stdin.take() {
            i.write_all(format!("{token}\n").as_bytes())
                .map_err(other)?;
            // An older server reads only the token line: ignore its EPIPE.
            let listed = serde_json::to_string(&plan.listed).unwrap_or_default();
            let _ = i.write_all(format!("{listed}\n").as_bytes());
        }
        let out = child.wait_with_output().map_err(other)?;
        if out.status.code() == Some(127) {
            return Err(RegisterError::NotInstalled);
        }
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let err = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            return Err(RegisterError::Other(format!(
                "mcp-forward register failed ({}): {err}",
                out.status
            )));
        }
        let v: serde_json::Value = serde_json::from_slice(&out.stdout)
            .map_err(|e| RegisterError::Other(format!("bad register answer: {e}")))?;
        Ok(v["socket"].as_str().map(str::to_string))
    }

    fn unregister(&mut self, session: &str) {
        self.bounded(self.run_args(&unregister_script(session)), UNREGISTER_FOR);
    }

    fn forward(&mut self, remote: &str, local: &Path) -> anyhow::Result<()> {
        let out = self.quiet(self.control_args("forward", Some((remote, local))))?;
        if !out.status.success() {
            anyhow::bail!(
                "ssh -O forward failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(())
    }

    fn cancel(&mut self, remote: &str, local: &Path) {
        self.bounded(
            self.control_args("cancel", Some((remote, local))),
            CONTROL_FOR,
        );
    }

    fn exit(&mut self) {
        if self.ctl.exists() {
            self.bounded(self.control_args("exit", None), CONTROL_FOR);
        }
    }
}

/// [`Remote`] over jonggrang's tunnel (docs/tunnel.md): the attach's own
/// iroh link to the machine. `mcp-forward` runs as an argv exec request
/// (a `control` device may run it), the token on stdin; the reverse
/// forward is a fwd stream, whose host socket goes when the stream or the
/// link closes.
#[derive(Clone)]
pub struct Tunnel {
    link: Arc<jg_tunnel::fwd::Link>,
}

impl Tunnel {
    pub fn new(link: jg_tunnel::fwd::Link) -> Self {
        Tunnel {
            link: Arc::new(link),
        }
    }

    fn argv(sub: &str, args: Vec<String>) -> jg_tunnel::mode::ExecRequest {
        let mut v = vec![
            "jonggrang".to_string(),
            "mcp-forward".to_string(),
            sub.into(),
        ];
        v.extend(args);
        jg_tunnel::mode::ExecRequest::Argv(v)
    }
}

impl Remote for Tunnel {
    fn register(
        &mut self,
        session: &str,
        plan: &Plan,
        token: &str,
    ) -> Result<Option<String>, RegisterError> {
        let listed = serde_json::to_string(&plan.listed).unwrap_or_default();
        let stdin = format!("{token}\n{listed}\n");
        let out = self
            .link
            .exec(
                &Self::argv("register", register_args(session, plan)),
                stdin.as_bytes(),
                Duration::from_secs(30),
            )
            .map_err(|e| RegisterError::Other(format!("{e:#}")))?;
        if let Some(why) = out.error {
            return Err(RegisterError::Other(format!("the host refused: {why}")));
        }
        if out.code != Some(0) {
            let err = String::from_utf8_lossy(&out.stderr);
            let err = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            return Err(RegisterError::Other(format!(
                "mcp-forward register failed ({:?}): {err}",
                out.code
            )));
        }
        let v: serde_json::Value = serde_json::from_slice(&out.stdout)
            .map_err(|e| RegisterError::Other(format!("bad register answer: {e}")))?;
        Ok(v["socket"].as_str().map(str::to_string))
    }

    fn unregister(&mut self, session: &str) {
        let args = vec!["--session".to_string(), session.to_string()];
        let _ = self
            .link
            .exec(&Self::argv("unregister", args), b"", UNREGISTER_FOR);
    }

    fn forward(&mut self, remote: &str, local: &Path) -> anyhow::Result<()> {
        self.link.forward(remote, local)
    }

    fn cancel(&mut self, remote: &str, _local: &Path) {
        self.link.cancel(remote);
    }

    fn exit(&mut self) {
        self.link.close();
    }
}

/// How one attach reaches the machine: ssh or the tunnel.
#[derive(Clone)]
pub enum Via {
    Ssh(Ssh),
    Tunnel(Tunnel),
}

impl Remote for Via {
    fn register(
        &mut self,
        session: &str,
        plan: &Plan,
        token: &str,
    ) -> Result<Option<String>, RegisterError> {
        match self {
            Via::Ssh(r) => r.register(session, plan, token),
            Via::Tunnel(r) => r.register(session, plan, token),
        }
    }
    fn unregister(&mut self, session: &str) {
        match self {
            Via::Ssh(r) => r.unregister(session),
            Via::Tunnel(r) => r.unregister(session),
        }
    }
    fn forward(&mut self, remote: &str, local: &Path) -> anyhow::Result<()> {
        match self {
            Via::Ssh(r) => r.forward(remote, local),
            Via::Tunnel(r) => r.forward(remote, local),
        }
    }
    fn cancel(&mut self, remote: &str, local: &Path) {
        match self {
            Via::Ssh(r) => r.cancel(remote, local),
            Via::Tunnel(r) => r.cancel(remote, local),
        }
    }
    fn exit(&mut self) {
        match self {
            Via::Ssh(r) => r.exit(),
            Via::Tunnel(r) => r.exit(),
        }
    }
}

/// A one-line note to the attach's log (the terminal belongs to candi
/// once it runs): `<runtime dir>/attach.log`.
fn log(msg: &str) {
    let Some(dir) = wire::runtime_dir() else {
        return;
    };
    if wire::private_dir(&dir).is_err() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("attach.log"))
    {
        let _ = writeln!(f, "{} {msg}", crate::style::now());
    }
}

/// The live state: what is registered and forwarded now.
pub struct Live<R: Remote> {
    remote: R,
    base: PathBuf,
    session: String,
    machine: Option<String>,
    token: String,
    registry: Option<PathBuf>,
    /// The registry as last read.
    last: Registry,
    /// The plan last registered (`None`: not yet).
    registered: Option<Plan>,
    bridge: Option<Bridge>,
    /// The local confirm authority for the whole attach: its grants outlive
    /// a bridge restart.
    broker: Arc<Broker>,
    /// The server socket forwarded now, and the local socket it points at.
    forwarded: Option<(String, PathBuf)>,
    retry_until: Option<Instant>,
    pending: bool,
}

impl<R: Remote> Live<R> {
    pub fn new(
        remote: R,
        base: PathBuf,
        session: &str,
        machine: Option<String>,
        registry: Option<PathBuf>,
        reg: Registry,
    ) -> std::io::Result<Self> {
        let broker = Broker::start(&base)?;
        Ok(Live {
            remote,
            broker,
            base,
            session: session.to_string(),
            machine,
            token: wire::new_token()?,
            registry,
            last: reg,
            registered: None,
            bridge: None,
            forwarded: None,
            retry_until: None,
            pending: true,
        })
    }

    fn plan(&self) -> Plan {
        plan(&self.last, self.machine.as_deref(), &self.session)
    }

    /// The bridge's socket, while there is one.
    #[cfg(test)]
    pub fn bridge_socket(&self) -> Option<&Path> {
        self.bridge.as_ref().map(Bridge::socket)
    }

    /// The server socket forwarded now.
    #[cfg(test)]
    pub fn forwarded(&self) -> Option<&str> {
        self.forwarded.as_ref().map(|(r, _)| r.as_str())
    }

    /// Bring bridge, registration and forward in line with the registry.
    /// `Err`: the register failed (kept pending for a retry).
    pub fn sync(&mut self) -> Result<(), RegisterError> {
        let plan = self.plan();
        // The local side first: removed entries are refused at once.
        if plan.names.is_empty() {
            self.bridge = None;
        } else if let Some(b) = &self.bridge {
            b.set_entries(plan.entries.clone());
        } else {
            let b = Bridge::start(
                &self.base,
                &self.token,
                plan.entries.clone(),
                Arc::clone(&self.broker),
            )
            .map_err(|e| RegisterError::Other(format!("local bridge: {e}")))?;
            self.bridge = Some(b);
        }
        let same_server_view = self.registered.as_ref().is_some_and(|r| {
            r.names == plan.names && r.tools == plan.tools && r.confirm == plan.confirm
        });
        if same_server_view && self.forwarded.is_some() == !plan.names.is_empty() {
            self.pending = false;
            return Ok(());
        }
        let mut plan = plan;
        if let Some(b) = &self.bridge {
            plan.listed = list_all(b.socket(), &self.token, &plan);
        }
        let socket = self.remote.register(&self.session, &plan, &self.token)?;
        self.registered = Some(plan.clone());
        self.pending = false;
        let local = self.bridge.as_ref().map(|b| b.socket().to_path_buf());
        let want = socket.zip(local);
        if want != self.forwarded {
            if let Some((r, l)) = self.forwarded.take() {
                self.remote.cancel(&r, &l);
            }
            if let Some((r, l)) = want {
                self.remote
                    .forward(&r, &l)
                    .map_err(|e| RegisterError::Other(format!("{e:#}")))?;
                self.forwarded = Some((r, l));
            }
        }
        Ok(())
    }

    /// Re-read the registry; sync when it changed or a register is
    /// pending.
    pub fn poll(&mut self) {
        if let Some(path) = &self.registry {
            if let Ok(reg) = Registry::load(path) {
                if reg != self.last {
                    self.last = reg;
                    self.pending = true;
                }
            }
        }
        if !self.pending {
            return;
        }
        if let Some(until) = self.retry_until {
            if Instant::now() > until {
                return;
            }
        }
        match self.sync() {
            Ok(()) => self.retry_until = None,
            Err(e) => {
                self.pending = true;
                if self.retry_until.is_none() {
                    self.retry_until = Some(Instant::now() + RETRY_FOR);
                }
                if let RegisterError::Other(m) = e {
                    log(&format!("local MCP: {m}"));
                }
            }
        }
    }

    /// Detach: unregister, drop the forward and the bridge, close ssh.
    pub fn close(&mut self) {
        if self.registered.is_some() {
            self.remote.unregister(&self.session);
        }
        if let Some((r, l)) = self.forwarded.take() {
            self.remote.cancel(&r, &l);
        }
        self.bridge = None;
        self.remote.exit();
    }
}

impl Forwarding {
    /// The env vars that let the local candi client show confirm prompts
    /// ([`crate::localmcp::confirm`]).
    pub fn client_env(&self) -> Vec<(String, String)> {
        self.live.lock().unwrap().broker.client_env()
    }
}

/// Forwarding for one attach; dropping it detaches ([`cleanup`]).
pub struct Forwarding {
    live: Arc<Mutex<Live<Via>>>,
    stop: Arc<AtomicBool>,
    watcher: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Forwarding {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(w) = self.watcher.take() {
            let _ = w.join();
        }
        cleanup();
    }
}

/// What [`cleanup`] undoes: the attach's forwarding, as far as it got.
struct Active<R: Remote> {
    /// The attach's private dir (everything local is inside).
    dir: PathBuf,
    /// Closes the master when the live state is out of reach.
    fallback: R,
    live: Option<Arc<Mutex<Live<R>>>>,
    stop: Option<Arc<AtomicBool>>,
}

impl<R: Remote> Active<R> {
    /// Unregister, cancel the forward, stop the bridge, close the master
    /// (each bounded), then remove the dir.
    fn undo(mut self, lock_for: Duration) {
        if let Some(s) = &self.stop {
            s.store(true, Ordering::SeqCst);
        }
        let mut closed = false;
        if let Some(live) = &self.live {
            let deadline = Instant::now() + lock_for;
            loop {
                match live.try_lock() {
                    Ok(mut l) => {
                        l.close();
                        closed = true;
                        break;
                    }
                    Err(std::sync::TryLockError::Poisoned(p)) => {
                        p.into_inner().close();
                        closed = true;
                        break;
                    }
                    Err(std::sync::TryLockError::WouldBlock) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(std::sync::TryLockError::WouldBlock) => break,
                }
            }
        }
        if !closed {
            self.fallback.exit();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// This process's attach (one per process).
static ACTIVE: Mutex<Option<Active<Via>>> = Mutex::new(None);

fn set_active(f: impl FnOnce(&mut Option<Active<Via>>)) {
    f(&mut ACTIVE.lock().unwrap_or_else(|e| e.into_inner()));
}

/// Detach the local MCP forwarding now, at most once per attach: from
/// [`Forwarding`]'s drop, or from candi's termination hook before an
/// attach ended by SIGINT, SIGTERM or SIGHUP exits (which skips the drop).
pub fn cleanup() {
    let active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(a) = active {
        a.undo(LOCK_FOR);
    }
}

/// The owner record of an attach's dir.
const OWNER: &str = "owner";

/// A process's start time (field 22 of its procfs `stat`), to tell a
/// reused pid from the owner; `None` off Linux.
fn start_time(pid: u32) -> Option<String> {
    let stat =
        std::fs::read_to_string(Path::new("/proc").join(pid.to_string()).join("stat")).ok()?;
    // The command may hold spaces and parentheses: fields after the last ')'.
    let rest = stat.rsplit_once(')')?.1;
    rest.split_whitespace().nth(19).map(str::to_string)
}

/// Write `dir/owner` for this process.
fn write_owner(dir: &Path, target: &str) -> std::io::Result<()> {
    let pid = std::process::id();
    let v = serde_json::json!({"pid": pid, "start": start_time(pid), "target": target});
    wire::write_private(&dir.join(OWNER), v.to_string().as_bytes())
}

/// Whether the process an owner record names still runs.
fn owner_alive(owner: &serde_json::Value) -> bool {
    let Some(pid) = owner["pid"].as_u64().and_then(|p| i32::try_from(p).ok()) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: kill with signal 0 only checks that the pid exists.
    let exists = unsafe { libc::kill(pid, 0) } == 0
        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
    if !exists {
        return false;
    }
    match (owner["start"].as_str(), start_time(pid as u32)) {
        (Some(want), Some(now)) => want == now,
        _ => true,
    }
}

/// Remove the attach dirs under `base` whose owner process is gone (closing
/// a master still running there first). Dirs without an owner record (the
/// server side's registrations, when attaching from the host itself) are
/// never touched. Returns how many went.
pub fn sweep_stale(base: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(base) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let dir = e.path();
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(dir.join(OWNER)) else {
            continue;
        };
        let owner: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if owner_alive(&owner) {
            continue;
        }
        let mut ssh = Ssh {
            target: owner["target"].as_str().unwrap_or("localhost").to_string(),
            ctl: dir.join("c"),
        };
        ssh.exit();
        if std::fs::remove_dir_all(&dir).is_ok() {
            n += 1;
        }
    }
    n
}

/// The saved machines (`jonggrang machine list --json`), from this binary.
fn machine_list() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let out = Command::new(exe)
        .args(["machine", "list", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// How [`start`] reaches the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// The attach's own ssh master.
    Ssh,
    /// The tunnel (`target` is a saved tunnel machine).
    Tunnel,
}

/// Start forwarding for an attach to `session` on `target`. `None` (and
/// nothing done) when the registry is empty or missing; errors are told
/// on stderr and leave the attach as it is.
pub fn start(target: &str, session: &str, transport: Transport) -> Option<Forwarding> {
    let path = store::default_path()?;
    let reg = match Registry::load(&path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("local MCP: not forwarding ({e:#})");
            return None;
        }
    };
    if reg.servers.is_empty() {
        return None;
    }
    match start_with(target, session, path, reg, transport) {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("local MCP: not forwarding ({e:#})");
            None
        }
    }
}

fn start_with(
    target: &str,
    session: &str,
    path: PathBuf,
    reg: Registry,
    transport: Transport,
) -> anyhow::Result<Forwarding> {
    let base =
        wire::runtime_dir().ok_or_else(|| anyhow::anyhow!("no $XDG_RUNTIME_DIR or $HOME"))?;
    let machine = machine_list().and_then(|j| machine_label(&j, target));
    let swept = sweep_stale(&base);
    if swept > 0 {
        log(&format!("local MCP: removed {swept} stale attach dir(s)"));
    }
    let dir = base.join(wire::random_hex(8)?);
    wire::private_dir(&dir)?;
    let ssh = Ssh {
        target: target.to_string(),
        ctl: dir.join("c"),
    };
    // From here a signal undoes what exists so far.
    set_active(|a| {
        *a = Some(Active {
            dir: dir.clone(),
            fallback: Via::Ssh(ssh.clone()),
            live: None,
            stop: None,
        })
    });
    if let Err(e) = write_owner(&dir, target) {
        cleanup();
        return Err(e.into());
    }
    let via = match transport {
        Transport::Ssh => match ssh.start() {
            Ok(()) => Via::Ssh(ssh),
            Err(e) => {
                cleanup();
                return Err(e.context("opening the ssh connection for local MCP"));
            }
        },
        Transport::Tunnel => {
            let link = jg_tunnel::store::TunnelDir::default_dir()
                .and_then(|d| jg_tunnel::fwd::Link::connect(&d, target));
            match link {
                Ok(l) => {
                    let t = Via::Tunnel(Tunnel::new(l));
                    set_active(|a| {
                        if let Some(a) = a {
                            a.fallback = t.clone();
                        }
                    });
                    t
                }
                Err(e) => {
                    cleanup();
                    return Err(e.context("opening the tunnel link for local MCP"));
                }
            }
        }
    };
    // The bridge and the confirm broker live inside the attach's dir.
    let mut live = match Live::new(via, dir.clone(), session, machine, Some(path), reg) {
        Ok(l) => l,
        Err(e) => {
            cleanup();
            return Err(e.into());
        }
    };
    match live.sync() {
        Ok(()) => {
            let n = live.registered.as_ref().map_or(0, |p| p.names.len());
            if n > 0 {
                eprintln!("local MCP: forwarding {n} server(s) to session {session}");
            }
        }
        // candi installs the binary: the watcher retries.
        Err(RegisterError::NotInstalled) => {
            live.retry_until = Some(Instant::now() + RETRY_FOR);
        }
        Err(RegisterError::Other(m)) => {
            eprintln!("local MCP: {m} (retrying in the background)");
            live.retry_until = Some(Instant::now() + RETRY_FOR);
        }
    }
    let live = Arc::new(Mutex::new(live));
    let stop = Arc::new(AtomicBool::new(false));
    set_active(|a| {
        if let Some(a) = a {
            a.live = Some(Arc::clone(&live));
            a.stop = Some(Arc::clone(&stop));
        }
    });
    let (l, s) = (Arc::clone(&live), Arc::clone(&stop));
    let watcher = std::thread::spawn(move || {
        while !s.load(Ordering::SeqCst) {
            for _ in 0..10 {
                if s.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            l.lock().unwrap().poll();
        }
    });
    Ok(Forwarding {
        live,
        stop,
        watcher: Some(watcher),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::localmcp::store::{Scope, Transport};

    fn entry(name: &str, tools: &[&str]) -> Entry {
        let mut env = BTreeMap::new();
        env.insert("SECRET_TOKEN".to_string(), "s3cr3t-value".to_string());
        Entry {
            name: name.into(),
            enabled: true,
            confirm: false,
            tools: tools.iter().map(|t| t.to_string()).collect(),
            scope: Scope::everywhere(),
            transport: Transport::Stdio {
                command: "secret-cmd".into(),
                args: vec!["--key=hidden-arg".into()],
                cwd: None,
                env,
            },
        }
    }

    fn reg(entries: Vec<Entry>) -> Registry {
        Registry { servers: entries }
    }

    #[test]
    fn plan_takes_enabled_in_scope_entries() {
        let mut off = entry("off", &[]);
        off.enabled = false;
        let mut other = entry("other", &[]);
        other.scope = Scope {
            all: false,
            machines: vec!["box".into()],
            sessions: vec![],
        };
        let mut c = entry("chrome", &["navigate"]);
        c.confirm = true;
        let r = reg(vec![entry("gh", &[]), off, other, c]);
        let p = plan(&r, None, "proj");
        assert_eq!(p.names, ["chrome", "gh"]);
        assert_eq!(p.tools.len(), 1);
        assert_eq!(p.confirm, ["chrome"]);
        assert_eq!(
            plan(&r, Some("box"), "proj").names,
            ["chrome", "gh", "other"]
        );
    }

    #[test]
    fn machine_label_matches_the_target() {
        let j = r#"[{"id":"1","label":"box","target":"me@box","session":"default","enabled":true,"selected":false}]"#;
        assert_eq!(machine_label(j, "me@box").as_deref(), Some("box"));
        assert_eq!(machine_label(j, "other"), None);
        assert_eq!(machine_label("garbage", "me@box"), None);
    }

    #[test]
    fn ssh_argv_carries_no_secret() {
        let ssh = Ssh {
            target: "me@box".into(),
            ctl: PathBuf::from("/rt/abcd/c"),
        };
        let mut c = entry("chrome", &["navigate", "click"]);
        c.confirm = true;
        let p = plan(&reg(vec![entry("gh", &[]), c]), None, "proj");
        let script = register_script("proj", &p);
        assert!(
            script.contains("mcp-forward register --session proj --names 'chrome,gh'"),
            "{script}"
        );
        assert!(
            script.contains("--tools 'chrome=navigate,click'"),
            "{script}"
        );
        assert!(script.contains("--confirm chrome"));
        let token = "ab".repeat(32);
        let all: Vec<Vec<OsString>> = vec![
            ssh.master_args(),
            ssh.run_args(&script),
            ssh.run_args(&unregister_script("proj")),
            ssh.control_args("forward", Some(("/srv/x/s", Path::new("/rt/y/b")))),
            ssh.control_args("exit", None),
        ];
        for argv in &all {
            for a in argv {
                let a = a.to_string_lossy();
                for secret in ["secret-cmd", "hidden-arg", "SECRET_TOKEN", "s3cr3t", &token] {
                    assert!(!a.contains(secret), "{secret} in {a}");
                }
            }
        }
        let m: Vec<String> = ssh
            .master_args()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        for o in [
            "StreamLocalBindUnlink=yes",
            "ForwardAgent=no",
            "ControlPersist=no",
        ] {
            assert!(m.iter().any(|a| a == o), "{o}");
        }
        assert_eq!(
            ssh.control_args("forward", Some(("/srv/x/s", Path::new("/rt/y/b"))))[5],
            OsString::from("/srv/x/s:/rt/y/b")
        );
    }

    #[derive(Default)]
    struct Calls(Vec<String>);

    struct Fake {
        calls: Arc<Mutex<Calls>>,
        n: usize,
        missing: usize,
    }

    impl Remote for Fake {
        fn register(
            &mut self,
            session: &str,
            plan: &Plan,
            token: &str,
        ) -> Result<Option<String>, RegisterError> {
            assert!(wire::valid_token(token));
            if self.missing > 0 {
                self.missing -= 1;
                return Err(RegisterError::NotInstalled);
            }
            self.n += 1;
            self.calls.lock().unwrap().0.push(format!(
                "register {session} {} {:?}",
                plan.names.join(","),
                plan.tools
            ));
            Ok((!plan.names.is_empty()).then(|| format!("/srv/{}/s", self.n)))
        }
        fn unregister(&mut self, session: &str) {
            self.calls
                .lock()
                .unwrap()
                .0
                .push(format!("unregister {session}"));
        }
        fn forward(&mut self, remote: &str, _: &Path) -> anyhow::Result<()> {
            self.calls
                .lock()
                .unwrap()
                .0
                .push(format!("forward {remote}"));
            Ok(())
        }
        fn cancel(&mut self, remote: &str, _: &Path) {
            self.calls
                .lock()
                .unwrap()
                .0
                .push(format!("cancel {remote}"));
        }
        fn exit(&mut self) {
            self.calls.lock().unwrap().0.push("exit".into());
        }
    }

    fn take(c: &Arc<Mutex<Calls>>) -> Vec<String> {
        std::mem::take(&mut c.lock().unwrap().0)
    }

    #[test]
    fn live_reload_follows_the_registry() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("cfg").join("local-mcp.toml");
        let mut gh_off = entry("gh", &[]);
        gh_off.enabled = false;
        reg(vec![gh_off.clone()]).save(&path).unwrap();
        let calls = Arc::new(Mutex::new(Calls::default()));
        let fake = Fake {
            calls: Arc::clone(&calls),
            n: 0,
            missing: 1,
        };
        let base = d.path().join("rt");
        let r0 = Registry::load(&path).unwrap();
        let mut live = Live::new(fake, base, "proj", None, Some(path.clone()), r0).unwrap();
        // Not installed yet: retried on the next poll.
        assert!(matches!(live.sync(), Err(RegisterError::NotInstalled)));
        live.poll();
        // Nothing in scope: registered empty (clears the server), no bridge.
        assert_eq!(take(&calls), ["register proj  {}"]);
        assert!(live.bridge_socket().is_none() && live.forwarded().is_none());
        live.poll();
        assert!(take(&calls).is_empty(), "unchanged registry: nothing runs");
        // Empty to non-empty: bridge, register, forward.
        reg(vec![entry("gh", &[])]).save(&path).unwrap();
        live.poll();
        assert_eq!(take(&calls), ["register proj gh {}", "forward /srv/2/s"]);
        let sock = live.bridge_socket().unwrap().to_path_buf();
        assert!(sock.exists());
        // An allowlist change re-registers; the new server socket is
        // forwarded and the old one cancelled.
        reg(vec![entry("gh", &["echo"])]).save(&path).unwrap();
        live.poll();
        assert_eq!(
            take(&calls),
            [
                "register proj gh {\"gh\": [\"echo\"]}",
                "cancel /srv/2/s",
                "forward /srv/3/s"
            ]
        );
        assert_eq!(live.bridge_socket(), Some(sock.as_path()), "same bridge");
        // A local-only change (the command) reaches the bridge, not the server.
        let mut moved = entry("gh", &["echo"]);
        if let Transport::Stdio { command, .. } = &mut moved.transport {
            *command = "other-cmd".into();
        }
        reg(vec![moved]).save(&path).unwrap();
        live.poll();
        assert!(take(&calls).is_empty());
        // Disabled: registered empty, forward and bridge gone.
        reg(vec![gh_off]).save(&path).unwrap();
        live.poll();
        assert_eq!(take(&calls), ["register proj  {}", "cancel /srv/3/s"]);
        assert!(live.bridge_socket().is_none());
        assert!(!sock.exists());
        live.close();
        assert_eq!(take(&calls), ["unregister proj", "exit"]);
    }

    /// The server side for real (`mcp-forward` state in a temp dir), with
    /// a symlink standing in for ssh's reverse forward.
    struct Chain {
        server: PathBuf,
    }

    impl Remote for Chain {
        fn register(
            &mut self,
            session: &str,
            plan: &Plan,
            token: &str,
        ) -> Result<Option<String>, RegisterError> {
            let ch = crate::localmcp::forward::register_with(
                &self.server,
                session,
                &plan.names,
                plan.tools.clone(),
                &plan.confirm,
                plan.listed.clone(),
                token,
            )
            .map_err(|e| RegisterError::Other(e.to_string()))?;
            Ok(ch.state.socket().map(|p| p.display().to_string()))
        }
        fn unregister(&mut self, session: &str) {
            crate::localmcp::forward::unregister(&self.server, session).unwrap();
        }
        fn forward(&mut self, remote: &str, local: &Path) -> anyhow::Result<()> {
            std::os::unix::fs::symlink(local, remote)?;
            Ok(())
        }
        fn cancel(&mut self, remote: &str, _: &Path) {
            let _ = std::fs::remove_file(remote);
        }
        fn exit(&mut self) {}
    }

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
        fn wait(&self, n: usize) -> Vec<serde_json::Value> {
            let lines = || -> Vec<serde_json::Value> {
                String::from_utf8(self.0.lock().unwrap().clone())
                    .unwrap()
                    .lines()
                    .map(|l| serde_json::from_str(l).unwrap())
                    .collect()
            };
            for _ in 0..500 {
                if lines().len() >= n {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            lines()
        }
    }

    #[test]
    fn proxy_reaches_the_local_process_through_the_bridge() {
        let d = tempfile::tempdir().unwrap();
        let server = d.path().join("srv");
        wire::private_dir(&server).unwrap();
        let script = r#"while IFS= read -r l; do case "$l" in *jg-init*) printf '%s\n' '{"jsonrpc":"2.0","id":"jg-init","result":{}}';; *tools/list*) printf '%s\n' '{"jsonrpc":"2.0","id":"jg-tools","result":{"tools":[{"name":"echo","description":"echoes"},{"name":"other"}]}}';; *'"id":'*) printf '{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"%s"}]}}\n' "$GREETING";; esac; done"#;
        let mut env = BTreeMap::new();
        env.insert("GREETING".to_string(), "hi-from-local".to_string());
        let gh = Entry {
            tools: vec!["echo".into()],
            transport: Transport::Stdio {
                command: "sh".into(),
                args: vec!["-c".into(), script.into()],
                cwd: None,
                env,
            },
            ..entry("gh", &[])
        };
        let mut live = Live::new(
            Chain {
                server: server.clone(),
            },
            d.path().join("rt"),
            "proj",
            None,
            None,
            reg(vec![gh]),
        )
        .unwrap();
        live.sync().unwrap();
        // Nothing the server stores names the command or the env value.
        for f in walk(&server) {
            if let Ok(text) = std::fs::read_to_string(&f) {
                assert!(
                    !text.contains("GREETING") && !text.contains("hi-from"),
                    "{f:?}"
                );
            }
        }
        let out = Buf::default();
        let mut p =
            crate::localmcp::proxy::Proxy::new("gh", "proj", server.clone(), Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo"}}"#);
        let l = out.wait(1);
        assert_eq!(
            l[0]["result"]["content"][0]["text"], "hi-from-local",
            "{l:?}"
        );
        // Detached: calls are not connected, the list comes from the cache
        // the register stored (allowlisted tools only).
        live.close();
        p.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"echo"}}"#);
        p.handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
        let l = out.wait(3);
        assert_eq!(
            l.iter().find(|v| v["id"] == 3).unwrap()["result"]["tools"],
            serde_json::json!([{"name":"echo","description":"echoes","inputSchema":{"type":"object"}}]),
            "{l:?}"
        );
        assert!(
            l.iter().any(|v| v["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("not connected"))),
            "{l:?}"
        );
    }

    /// Set in the child of [`a_termination_signal_undoes_the_forwarding`]:
    /// the attach's base dir.
    const CHILD_VAR: &str = "JG_TEST_ATTACH_SIGNAL_CHILD";

    /// The child half: an attach's forwarding (owner record, confirm
    /// broker, bridge), candi's termination hook installed, then wait to
    /// be killed.
    #[test]
    fn attach_signal_child() {
        let Some(base) = std::env::var_os(CHILD_VAR).map(PathBuf::from) else {
            return;
        };
        let dir = base.join("attach");
        wire::private_dir(&dir).unwrap();
        // No master: `exit` has no control socket to talk to, no ssh runs.
        let ssh = Ssh {
            target: "nowhere.invalid".into(),
            ctl: dir.join("c"),
        };
        write_owner(&dir, &ssh.target).unwrap();
        let mut live = Live::new(
            Via::Ssh(ssh.clone()),
            dir.clone(),
            "proj",
            None,
            None,
            reg(vec![]),
        )
        .unwrap();
        let broker = Arc::clone(&live.broker);
        live.bridge =
            Some(Bridge::start(&dir, &"ab".repeat(32), vec![entry("gh", &[])], broker).unwrap());
        let live = Arc::new(Mutex::new(live));
        let stop = Arc::new(AtomicBool::new(false));
        set_active(|a| {
            *a = Some(Active {
                dir: dir.clone(),
                fallback: Via::Ssh(ssh),
                live: Some(live),
                stop: Some(stop),
            })
        });
        candi::set_remote_termination_hook(cleanup);
        std::fs::write(base.join("ready"), "").unwrap();
        std::thread::sleep(Duration::from_secs(30));
        panic!("not killed");
    }

    #[test]
    fn a_termination_signal_undoes_the_forwarding() {
        use std::os::unix::process::ExitStatusExt;
        for sig in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
            let d = tempfile::tempdir().unwrap();
            let base = d.path().join("mcp");
            wire::private_dir(&base).unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "remote::localmcp::tests::attach_signal_child",
                    "--nocapture",
                ])
                .envs([(CHILD_VAR, &base)])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            while !base.join("ready").exists() {
                assert!(Instant::now() < deadline, "child never got ready");
                std::thread::sleep(Duration::from_millis(20));
            }
            let dir = base.join("attach");
            assert!(dir.join(OWNER).exists());
            assert!(walk(&dir).len() >= 3, "owner, confirm and bridge sockets");
            // SAFETY: our own child.
            assert_eq!(unsafe { libc::kill(child.id() as i32, sig) }, 0);
            let status = child.wait().unwrap();
            assert_eq!(status.signal(), Some(sig), "default effect after the hook");
            assert!(!dir.exists(), "signal {sig}: {:?}", walk(&base));
        }
    }

    #[test]
    fn a_later_attach_sweeps_dirs_whose_owner_is_gone() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path();
        let mk = |name: &str, owner: Option<String>| {
            let dir = base.join(name);
            wire::private_dir(&dir).unwrap();
            std::fs::write(dir.join("b"), "").unwrap();
            if let Some(o) = owner {
                std::fs::write(dir.join(OWNER), o).unwrap();
            }
            dir
        };
        let mut gone = Command::new("true").spawn().unwrap();
        let gone_pid = gone.id();
        gone.wait().unwrap();
        let dead = mk(
            "dead",
            Some(format!(r#"{{"pid":{gone_pid},"target":"h"}}"#)),
        );
        let reused = mk(
            "reused",
            Some(format!(
                r#"{{"pid":{},"start":"not-my-start","target":"h"}}"#,
                std::process::id()
            )),
        );
        let mine = base.join("mine");
        wire::private_dir(&mine).unwrap();
        write_owner(&mine, "h").unwrap();
        let server = mk("server", None);
        let garbage = mk("garbage", Some("{".into()));
        let n = sweep_stale(base);
        assert!(!dead.exists() && !garbage.exists());
        assert!(mine.exists(), "a running attach's dir stays");
        assert!(server.exists(), "dirs without an owner record are not ours");
        if start_time(std::process::id()).is_some() {
            assert!(!reused.exists(), "a reused pid is told apart");
            assert_eq!(n, 3);
        }
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    /// The `jonggrang` binary next to this test binary (the gate builds
    /// it first).
    fn built_binary() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()?
            .ancestors()
            .skip(1)
            .map(|d| d.join("jonggrang"))
            .find(|b| b.is_file())
    }

    /// A [`Tunnel`] link from a fresh device key paired with `mode`.
    fn tunnel_link(
        host: &jg_tunnel::store::TunnelDir,
        d: &jg_tunnel::daemon::Daemon,
        key_path: &Path,
        mode: jg_tunnel::mode::Mode,
    ) -> Tunnel {
        use jg_tunnel::store::{Device, Devices};
        let key = jg_tunnel::load_or_create_secret_key(key_path).unwrap();
        let mut ds = Devices::default();
        ds.upsert(Device {
            id: key.public().to_string(),
            name: "laptop".into(),
            mode,
            added: 1,
            expires: None,
        });
        ds.save(&host.devices()).unwrap();
        d.reload().unwrap();
        let config = jg_tunnel::Config {
            relay: jg_tunnel::Relay::Disabled,
            accept: vec![],
            address_lookup: false,
            mdns: false,
            bind_addr: Some("127.0.0.1:0".parse().unwrap()),
        };
        Tunnel::new(jg_tunnel::fwd::Link::with(key, d.ticket(), config).unwrap())
    }

    /// Local MCP over the tunnel, end to end on one machine: the daemon
    /// in this process (relays off, 127.0.0.1), the built `jonggrang` as
    /// the host's (`mcp-forward` state in a sandbox dir), `jonggrang
    /// __fake-mcp` as the user's local server; an agent-side proxy calls
    /// a tool through the host's reverse socket, the fwd stream and the
    /// client bridge.
    #[test]
    fn local_mcp_round_trip_through_the_tunnel() {
        use jg_tunnel::daemon::{Daemon, DaemonConfig};
        use jg_tunnel::mode::Mode;
        let Some(bin) = built_binary() else {
            eprintln!("skipped: build jonggrang first (cargo build -p jg-cli)");
            return;
        };
        let t = tempfile::tempdir().unwrap();
        let server = t.path().join("srv");
        wire::private_dir(&server).unwrap();
        let host_exe = t.path().join("host-jonggrang");
        std::fs::write(
            &host_exe,
            format!(
                "#!/bin/sh\nJG_LOCAL_MCP_DIR='{}' exec '{}' \"$@\"\n",
                server.display(),
                bin.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&host_exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let host = jg_tunnel::store::TunnelDir::new(t.path().join("host"));
        let mut cfg = DaemonConfig::new(host.clone());
        cfg.relay = jg_tunnel::Relay::Disabled;
        cfg.address_lookup = false;
        cfg.mdns = false;
        cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
        cfg.exe = host_exe;
        cfg.fwd_root = Some(server.clone());
        let rt = jg_tunnel::tokio::runtime::Runtime::new().unwrap();
        let d = rt.block_on(Daemon::start(cfg)).unwrap();

        let fake = Entry {
            tools: vec!["echo".into()],
            transport: Transport::Stdio {
                command: bin.display().to_string(),
                args: vec!["__fake-mcp".into(), "--tools".into(), "echo,env".into()],
                cwd: None,
                env: BTreeMap::new(),
            },
            ..entry("fk", &[])
        };
        let link = tunnel_link(&host, &d, &t.path().join("key"), Mode::Control);
        let mut live = Live::new(
            Via::Tunnel(link),
            t.path().join("rt"),
            "proj",
            None,
            None,
            reg(vec![fake.clone()]),
        )
        .unwrap();
        live.sync().unwrap();
        let remote = PathBuf::from(live.forwarded().expect("a forward").to_string());
        assert!(remote.starts_with(&server), "{remote:?}");
        let mode = std::fs::metadata(&remote).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let parent = std::fs::metadata(remote.parent().unwrap()).unwrap();
        assert_eq!(parent.permissions().mode() & 0o777, 0o700);

        let out = Buf::default();
        let mut p =
            crate::localmcp::proxy::Proxy::new("fk", "proj", server.clone(), Box::new(out.clone()));
        p.handle(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo","arguments":{"x":"via-iroh"}}}"#);
        // Not allowlisted: refused by the client bridge.
        p.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"env","arguments":{"name":"HOME"}}}"#);
        let l = out.wait(2);
        let one = l.iter().find(|v| v["id"] == 1).expect("answer 1");
        assert!(
            one["result"]["content"][0]["text"]
                .as_str()
                .is_some_and(|s| s.contains("via-iroh")),
            "{l:?}"
        );
        let two = l.iter().find(|v| v["id"] == 2).expect("answer 2");
        assert!(two["error"].is_object(), "{l:?}");

        // Detach: unregister, the fwd stream and the link close; the host
        // socket goes.
        live.close();
        let start = Instant::now();
        while std::fs::symlink_metadata(&remote).is_ok() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "host socket left after detach"
            );
            std::thread::sleep(Duration::from_millis(50));
        }

        // A read-only device may not register.
        let link = tunnel_link(&host, &d, &t.path().join("key2"), Mode::ReadOnly);
        let mut ro = Live::new(
            Via::Tunnel(link),
            t.path().join("rt2"),
            "proj",
            None,
            None,
            reg(vec![fake]),
        )
        .unwrap();
        assert!(ro.sync().is_err());
        ro.close();
        rt.block_on(d.shutdown());
    }
}

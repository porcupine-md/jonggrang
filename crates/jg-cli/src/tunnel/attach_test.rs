//! `attach --remote` over iroh, end to end on one machine: the tunnel
//! daemon runs in this process (relays off, 127.0.0.1), the built
//! `jonggrang tunnel ssh-shim` is the client, and the host side is a
//! sandbox candi session (private session name, sandbox XDG dirs; never
//! the user's real sessions).

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use jg_tunnel::daemon::{Daemon, DaemonConfig};
use jg_tunnel::mode::Mode;
use jg_tunnel::store::{Device, Devices, Machine, Machines, TunnelDir};
use jg_tunnel::Relay;

/// The `jonggrang` binary next to this test binary (`cargo build -p
/// jg-cli` makes it; the gate builds first).
pub(super) fn built_binary() -> Option<PathBuf> {
    // `target/debug/deps/…` or `target/debug/build/jg-cli/<hash>/out/…`.
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .skip(1)
        .map(|d| d.join("jonggrang"))
        .find(|b| b.is_file())
}

/// Variables that would point a child at the user's own team or session.
pub(super) fn scrub(c: &mut Command) {
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy().into_owned();
        if k.starts_with("CANDI_")
            || k.starts_with("HERDR_")
            || (k.starts_with("JG_") && !k.starts_with("JG_E2E_"))
            || k.starts_with("XDG_")
        {
            c.env_remove(&k);
        }
    }
}

pub(super) struct Sandbox {
    pub(super) base: PathBuf,
    pub(super) bin: PathBuf,
    pub(super) session: String,
}

impl Sandbox {
    pub(super) fn new(bin: PathBuf) -> Sandbox {
        // Tests in this binary run in parallel: a counter keeps them apart.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let id = format!(
            "{:08x}{n}",
            std::process::id() ^ (jg_tunnel::store::now() as u32)
        );
        let base = PathBuf::from("/tmp").join(format!("jg-tun-{id}"));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["config", "state", "client"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        // Debug candi uses `candi-dev`, jg-runtime `candi`: one dir for both.
        for d in ["config", "state"] {
            let real = base.join(d).join("candi-dev");
            std::fs::create_dir_all(&real).unwrap();
            std::os::unix::fs::symlink(&real, base.join(d).join("candi")).unwrap();
        }
        let bin = pin_binary(&bin, &id, &base);
        // Written once, before anything runs it: rewriting it per call (as
        // host() once did) truncated it while the daemon was exec'ing it,
        // which failed that exec at random (ETXTBSY, or a half-written
        // script). write_executable writes from a sh child and renames it
        // in, so no write fd lives in this process either.
        let script = format!(
            "#!/bin/sh\nXDG_CONFIG_HOME='{c}' XDG_STATE_HOME='{s}' exec '{b}' \"$@\"\n",
            c = base.join("config").display(),
            s = base.join("state").display(),
            b = bin.display(),
        );
        jg_core::testexec::write_executable(&base.join("host-jonggrang"), script);
        Sandbox {
            base,
            bin,
            session: format!("jg-tun-{id}"),
        }
    }

    /// The host's `jonggrang`: the built binary in the sandbox dirs.
    pub(super) fn host_exe(&self) -> PathBuf {
        self.base.join("host-jonggrang")
    }

    pub(super) fn client_dir(&self) -> TunnelDir {
        TunnelDir::new(self.base.join("client").join("jonggrang").join("tunnel"))
    }

    /// `jonggrang tunnel ssh-shim <args>` as the client machine.
    fn shim(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.bin);
        scrub(&mut c);
        c.env("XDG_CONFIG_HOME", self.base.join("client"))
            .arg("tunnel")
            .arg("ssh-shim")
            .args(args);
        c
    }

    /// A host-side command, run directly (not through the tunnel).
    pub(super) fn host(&self, args: &[&str]) -> std::process::Output {
        let mut c = Command::new(self.host_exe());
        scrub(&mut c);
        c.args(args).stdin(Stdio::null()).output().unwrap()
    }

    pub(super) fn session_running(&self) -> bool {
        let out = self.host(&["runtime", "session", "list", "--json"]);
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        v["sessions"].as_array().is_some_and(|a| {
            a.iter()
                .any(|s| s["name"] == self.session.as_str() && s["running"] == true)
        })
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self.host(&["runtime", "--session", &self.session, "server", "stop"]);
        let _ = std::fs::remove_dir_all(&self.base);
        if self.bin.parent().and_then(|d| d.file_name()) == Some(PIN_DIR.as_ref()) {
            let _ = std::fs::remove_file(&self.bin);
        }
    }
}

/// Where [`pin_binary`] hard-links its copies, beside the built binary.
const PIN_DIR: &str = "jg-test-bins";

/// A private, stable path to `bin` for this sandbox. A concurrent `cargo
/// build` replaces `target/debug/jonggrang` (unlink, then link the new
/// one), so spawning it by name mid-test can fail with ENOENT or ETXTBSY.
/// A hard link beside it (same filesystem, no copy of the ~300 MB file)
/// keeps the inode this test started with; a copy into `fallback` is used
/// when linking fails. Waits up to 2 minutes for a rebuild to put the
/// binary back.
fn pin_binary(bin: &std::path::Path, id: &str, fallback: &std::path::Path) -> PathBuf {
    let start = Instant::now();
    loop {
        if bin.is_file() {
            if let Some(dir) = bin.parent().map(|d| d.join(PIN_DIR)) {
                let to = dir.join(format!("jonggrang-{id}"));
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::remove_file(&to);
                if std::fs::hard_link(bin, &to).is_ok() {
                    return to;
                }
            }
            // From a sh child: a copy written in this process could be
            // exec'd while a sibling test's fork still holds its write fd.
            let to = fallback.join("jonggrang");
            jg_core::testexec::copy_executable(bin, &to);
            return to;
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "{} is missing or unreadable (a cargo build replacing it?)",
            bin.display()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

pub(super) fn wait_for(what: &str, limit: Duration, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < limit, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub(super) fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

pub(super) fn pair(host: &TunnelDir, client: &TunnelDir, d: &Daemon, mode: Mode) {
    client.ensure().unwrap();
    let key = jg_tunnel::load_or_create_secret_key(&client.device_key()).unwrap();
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
    let ticket = d.ticket();
    Machines {
        machines: vec![Machine {
            name: "box".into(),
            id: ticket.id().to_string(),
            ticket: ticket.encode(),
            mode,
            added: 1,
            expires: None,
            transport: "iroh".into(),
            lite: Vec::new(),
        }],
    }
    .save(&client.machines())
    .unwrap();
}

#[test]
fn tunnel_attach_bridges_a_sandbox_session_over_iroh() {
    let Some(bin) = built_binary() else {
        eprintln!("skipped: build jonggrang first (cargo build -p jg-cli)");
        return;
    };
    let sb = Sandbox::new(bin);
    let host_dir = TunnelDir::new(sb.base.join("host").join("tunnel"));
    let rt = jg_tunnel::tokio::runtime::Runtime::new().unwrap();
    let mut cfg = DaemonConfig::new(host_dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.exe = sb.host_exe();
    let d = rt.block_on(Daemon::start(cfg)).unwrap();
    let client = sb.client_dir();

    // Not paired yet: the cause is named, exit 255 like ssh.
    client.ensure().unwrap();
    let _ = jg_tunnel::load_or_create_secret_key(&client.device_key()).unwrap();
    Machines {
        machines: vec![Machine {
            name: "box".into(),
            id: d.id().to_string(),
            ticket: d.ticket().encode(),
            mode: Mode::Control,
            added: 1,
            expires: None,
            transport: "iroh".into(),
            lite: Vec::new(),
        }],
    }
    .save(&client.machines())
    .unwrap();
    let out = sb
        .shim(&["-T", "box", "jonggrang --version"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(255), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("not paired"),
        "{}",
        text(&out.stderr)
    );

    pair(&host_dir, &client, &d, Mode::Control);

    // The version probe and the session list candi's attach runs.
    let out = sb
        .shim(&["-T", "box", "jonggrang --version"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains(env!("CARGO_PKG_VERSION")));
    let out = sb
        .shim(&["-C", "-T", "box", "jonggrang runtime session list --json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("sessions"),
        "{}",
        text(&out.stdout)
    );

    // Mode too low: a control device runs no shell.
    let out = sb.shim(&["-T", "box", "uname -a; id"]).output().unwrap();
    assert_eq!(out.status.code(), Some(255));
    assert!(text(&out.stderr).contains("mode"), "{}", text(&out.stderr));
    // An ssh option candi never uses is refused before dialing.
    let out = sb.shim(&["-L", "1:a:2", "box", "x"]).output().unwrap();
    assert_eq!(out.status.code(), Some(255));

    // The attach bridge: candi's remote-client-bridge for the private
    // session, through the tunnel; it starts the session's server.
    assert!(!sb.session_running());
    let bridge = format!(
        "jonggrang runtime --session {} remote-client-bridge",
        sb.session
    );
    let mut child = sb
        .shim(&["-T", "box", &bridge])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for(
        "the sandbox session over the tunnel",
        Duration::from_secs(30),
        || sb.session_running(),
    );
    // Detach: closing the client's side ends the bridge, the server stays.
    let mut stdin = child.stdin.take().unwrap();
    let _ = stdin.flush();
    drop(stdin);
    let start = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            panic!("the bridge did not end after its stdin closed");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(sb.session_running(), "the server outlives a detach");

    // Revoked: the device is refused at once.
    Devices::default().save(&host_dir.devices()).unwrap();
    d.reload().unwrap();
    let out = sb
        .shim(&["-T", "box", "jonggrang --version"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(255));
    assert!(
        text(&out.stderr).contains("not paired"),
        "{}",
        text(&out.stderr)
    );

    rt.block_on(d.shutdown());
}

/// `tunnel up --session S`: the sandbox session is listed and attaches;
/// `default` (any other session) is neither listed nor reachable; with
/// `--project` a session holding no shared project is refused too.
#[test]
fn tunnel_session_scope_lists_and_attaches_only_shared_sessions() {
    let Some(bin) = built_binary() else {
        eprintln!("skipped: build jonggrang first (cargo build -p jg-cli)");
        return;
    };
    let sb = Sandbox::new(bin);
    let host_dir = TunnelDir::new(sb.base.join("host").join("tunnel"));
    let rt = jg_tunnel::tokio::runtime::Runtime::new().unwrap();
    let mut cfg = DaemonConfig::new(host_dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.exe = sb.host_exe();
    cfg.sessions = vec![sb.session.clone()];
    let d = rt.block_on(Daemon::start(cfg.clone())).unwrap();
    let client = sb.client_dir();
    pair(&host_dir, &client, &d, Mode::Control);
    assert_eq!(
        d.status().scope.sessions,
        std::slice::from_ref(&sb.session),
        "tunnel status shows the scope"
    );

    // The list candi's attach picker reads: only the shared session.
    let out = sb
        .shim(&["-T", "box", "jonggrang runtime session list --json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let names: Vec<&str> = v["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["name"].as_str())
        .collect();
    assert!(!names.contains(&"default"), "{names:?}");
    let direct = text(&sb.host(&["runtime", "session", "list", "--json"]).stdout);
    assert!(
        direct.contains("\"default\""),
        "unscoped list has default: {direct}"
    );

    // Another session: refused, by name and by default.
    for cmd in [
        "jonggrang runtime --session default remote-client-bridge".to_string(),
        "jonggrang runtime status client --json".to_string(),
        "jonggrang runtime session attach default".to_string(),
        "jonggrang mcp-forward status --session default".to_string(),
    ] {
        let out = sb.shim(&["-T", "box", &cmd]).output().unwrap();
        assert_eq!(out.status.code(), Some(255), "{cmd}");
        assert!(
            text(&out.stderr).contains("session default is not shared by this tunnel"),
            "{cmd}: {}",
            text(&out.stderr)
        );
    }
    // Not tied to one session: refused.
    let out = sb
        .shim(&["-T", "box", "jonggrang runtime integration status"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(255));

    // The shared session attaches.
    assert!(!sb.session_running());
    let bridge = format!(
        "jonggrang runtime --session {} remote-client-bridge",
        sb.session
    );
    let mut child = sb
        .shim(&["-T", "box", &bridge])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for(
        "the shared session over the tunnel",
        Duration::from_secs(30),
        || sb.session_running(),
    );
    drop(child.stdin.take());
    let _ = child.kill();
    let _ = child.wait();
    rt.block_on(d.shutdown());

    // --project: the sandbox has no project, so no session holds one.
    cfg.sessions = Vec::new();
    cfg.operator_projects = vec![sb.base.clone()];
    let d = rt.block_on(Daemon::start(cfg)).unwrap();
    pair(&host_dir, &client, &d, Mode::Control);
    let cmd = format!(
        "jonggrang runtime --session {} remote-client-bridge",
        sb.session
    );
    let out = sb.shim(&["-T", "box", &cmd]).output().unwrap();
    assert_eq!(out.status.code(), Some(255));
    assert!(
        text(&out.stderr).contains("holds no project this tunnel shares"),
        "{}",
        text(&out.stderr)
    );
    rt.block_on(d.shutdown());
}

//! Two endpoints in one process, relays off (direct 127.0.0.1 addresses).

use super::*;
use crate::store::read_log;
use iroh::SecretKey;

struct Host {
    _t: tempfile::TempDir,
    d: Daemon,
    dir: TunnelDir,
}

async fn host(approve: Duration) -> Host {
    host_with(approve, |_| {}).await
}

async fn host_with(approve: Duration, tweak: impl FnOnce(&mut DaemonConfig)) -> Host {
    let t = tempfile::tempdir().unwrap();
    let dir = TunnelDir::new(t.path().join("tunnel"));
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.approve_timeout = approve;
    // `jonggrang …` runs echo: `jonggrang status` prints `status`.
    cfg.exe = "/bin/echo".into();
    tweak(&mut cfg);
    let d = Daemon::start(cfg).await.unwrap();
    Host { _t: t, d, dir }
}

async fn client() -> Tunnel {
    Tunnel::bind(
        SecretKey::generate(),
        Config {
            relay: Relay::Disabled,
            accept: vec![],
            address_lookup: false,
            mdns: false,
            bind_addr: Some("127.0.0.1:0".parse().unwrap()),
        },
    )
    .await
    .unwrap()
}

/// Opens an offer and answers its first request with `answer` (`None`:
/// never answer, keeping the offer open).
fn offer(
    h: &Host,
    mode: Mode,
    answer: Option<Answer>,
) -> (String, tokio::task::JoinHandle<Option<String>>) {
    let mut o = h.d.offer_pair(mode, Some(3600), Duration::from_secs(60));
    let code = o.code.clone();
    let task = tokio::spawn(async move {
        let a = o.requests.recv().await?;
        let name = a.name.clone();
        match answer {
            Some(ans) => a.answer(ans),
            None => {
                tokio::time::sleep(Duration::from_secs(30)).await;
                drop(a);
            }
        }
        Some(name)
    });
    (code, task)
}

fn argv(v: &[&str]) -> ExecRequest {
    ExecRequest::Argv(v.iter().map(|s| s.to_string()).collect())
}

fn events(h: &Host, kind: &str) -> Vec<Event> {
    read_log(&h.dir.log(), None)
        .unwrap()
        .into_iter()
        .filter(|e| e.event == kind)
        .collect()
}

#[tokio::test]
async fn pairing_round_trip_then_mode_enforced() {
    let h = host(Duration::from_secs(10)).await;
    let (code, approver) = offer(&h, Mode::Control, Some(Answer::Approve));
    let c = client().await;
    // The code is accepted in any case and without its dash.
    let typed = code.replace('-', "").to_ascii_lowercase();
    let reply = join(&c, h.d.ticket().addr, &typed, "laptop\u{7}")
        .await
        .unwrap();
    assert!(reply.ok, "{reply:?}");
    assert_eq!(reply.mode, Some(Mode::Control));
    assert!(reply.expires.is_some());
    assert_eq!(approver.await.unwrap().as_deref(), Some("laptop"));
    let devices = Devices::load(&h.dir.devices()).unwrap();
    let dev = devices.get(&c.id().to_string()).expect("device saved");
    assert_eq!((dev.name.as_str(), dev.mode), ("laptop", Mode::Control));
    assert_eq!(events(&h, "pair").len(), 1);
    // The code was one-time.
    let c2 = client().await;
    let again = join(&c2, h.d.ticket().addr, &code, "other").await.unwrap();
    assert!(!again.ok);

    // Control: allowlisted jonggrang commands run, a shell does not.
    let conn = c
        .endpoint()
        .connect(h.d.ticket().addr, StreamKind::Exec.alpn())
        .await
        .unwrap();
    let out = exec_on(conn.clone(), &argv(&["jonggrang", "status", "--json"]), b"")
        .await
        .unwrap();
    assert_eq!(out.code, Some(0), "{out:?}");
    assert_eq!(out.stdout, b"status --json\n");
    let out = exec_on(conn.clone(), &ExecRequest::Shell("echo hi".into()), b"")
        .await
        .unwrap();
    assert!(out.code.is_none());
    assert!(out.error.unwrap().contains("control devices"));
    assert_eq!(h.d.status().connections.len(), 1);
    // ssh needs full; candi is fine for control (refused by kind, not mode).
    let mut s = c.open(h.d.ticket().addr, StreamKind::Ssh).await.unwrap();
    assert!(s.recv.read_to_end(1024).await.is_err());
    conn.close(VarInt::from_u32(0), b"bye");
    assert!(events(&h, "refuse")
        .iter()
        .any(|e| e.kind.as_deref() == Some("ssh")));
    h.d.shutdown().await;
}

#[tokio::test]
async fn deny_wrong_code_timeout_and_nobody() {
    let h = host(Duration::from_millis(400)).await;
    let addr = h.d.ticket().addr;

    // Denied.
    let (code, _a) = offer(&h, Mode::Full, Some(Answer::Deny("not you".into())));
    let c = client().await;
    let r = join(&c, addr.clone(), &code, "x").await.unwrap();
    assert_eq!((r.ok, r.error.as_deref()), (false, Some("not you")));

    // Wrong code.
    let (_code, _b) = offer(&h, Mode::Full, Some(Answer::Approve));
    let r = join(&c, addr.clone(), "AAAA-AAAA", "x").await.unwrap();
    assert!(!r.ok && r.error.unwrap().contains("wrong"));

    // Nobody answers in time.
    h.d.cancel_offer(2);
    let (code, _c) = offer(&h, Mode::Full, None);
    let r = join(&c, addr.clone(), &code, "x").await.unwrap();
    assert!(!r.ok && r.error.unwrap().contains("timed out"), "timeout");

    // Nobody listening for approvals at all.
    let o = h.d.offer_pair(Mode::Full, None, Duration::from_secs(60));
    let code = o.code.clone();
    drop(o.requests);
    let r = join(&c, addr.clone(), &code, "x").await.unwrap();
    assert!(!r.ok && r.error.unwrap().contains("nobody"));

    assert!(Devices::load(&h.dir.devices()).unwrap().devices.is_empty());
    assert!(events(&h, "refuse").len() >= 4);
    h.d.shutdown().await;
}

#[tokio::test]
async fn unpaired_and_expired_devices_are_refused() {
    let h = host(Duration::from_secs(5)).await;
    let c = client().await;
    let conn = c
        .endpoint()
        .connect(h.d.ticket().addr, StreamKind::Exec.alpn())
        .await
        .unwrap();
    let err = exec_on(conn, &argv(&["jonggrang", "status"]), b"")
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("not paired"), "{err:#}");

    let mut ds = Devices::default();
    ds.upsert(Device {
        id: c.id().to_string(),
        name: "old".into(),
        mode: Mode::Full,
        added: 1,
        expires: Some(2),
    });
    ds.save(&h.dir.devices()).unwrap();
    h.d.reload().unwrap();
    let conn = c
        .endpoint()
        .connect(h.d.ticket().addr, StreamKind::Exec.alpn())
        .await
        .unwrap();
    let err = exec_on(conn, &argv(&["jonggrang", "status"]), b"")
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("expired"), "{err:#}");
    h.d.shutdown().await;
}

#[tokio::test]
async fn failed_pair_attempts_are_rate_limited() {
    let h = host(Duration::from_secs(5)).await;
    let addr = h.d.ticket().addr;
    let c = client().await;
    for _ in 0..PAIR_FAILS_PER_PEER {
        let r = join(&c, addr.clone(), "WRONG-CODE", "x").await.unwrap();
        assert!(!r.ok);
    }
    let (code, _a) = offer(&h, Mode::Full, Some(Answer::Approve));
    let err = join(&c, addr.clone(), &code, "x").await.unwrap_err();
    assert!(format!("{err:#}").contains("too many"), "{err:#}");
    // Another device is not locked out by this one.
    let c2 = client().await;
    assert!(join(&c2, addr, &code, "y").await.unwrap().ok);
    h.d.shutdown().await;
}

#[tokio::test]
async fn too_many_wrong_codes_close_the_offer() {
    let h = host(Duration::from_secs(5)).await;
    let addr = h.d.ticket().addr;
    let mut o = h.d.offer_pair(Mode::Full, None, Duration::from_secs(60));
    for i in 0..OFFER_MAX_FAILS {
        // A fresh key each time, so the per-device limit does not hit first.
        let c = client().await;
        let r = join(&c, addr.clone(), &format!("BAD{i}"), "x")
            .await
            .unwrap();
        assert!(!r.ok);
    }
    assert!(o.requests.recv().await.is_none(), "offer closed");
    let c = client().await;
    assert!(!join(&c, addr, &o.code, "x").await.unwrap().ok);
    h.d.shutdown().await;
}

#[tokio::test]
async fn revoke_closes_a_live_connection() {
    let h = host(Duration::from_secs(5)).await;
    let (code, _a) = offer(&h, Mode::Full, Some(Answer::Approve));
    let c = client().await;
    assert!(
        join(&c, h.d.ticket().addr, &code, "laptop")
            .await
            .unwrap()
            .ok
    );
    let conn = c
        .endpoint()
        .connect(h.d.ticket().addr, StreamKind::Exec.alpn())
        .await
        .unwrap();
    let running = tokio::spawn({
        let conn = conn.clone();
        async move { exec_on(conn, &ExecRequest::Shell("sleep 30".into()), b"").await }
    });
    // Wait until the host lists the connection.
    for _ in 0..100 {
        if !h.d.status().connections.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(h.d.status().connections.len(), 1);
    let mut ds = Devices::load(&h.dir.devices()).unwrap();
    ds.remove(&c.id().to_string()).unwrap();
    ds.save(&h.dir.devices()).unwrap();
    h.d.reload().unwrap();
    let r = tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .expect("closed at once")
        .unwrap();
    let err = r.unwrap_err();
    assert!(format!("{err:#}").contains("revoked"), "{err:#}");
    assert!(h.d.status().connections.is_empty());
    assert!(events(&h, "disconnect")
        .iter()
        .any(|e| e.reason.as_deref() == Some("revoked by the host")));
    h.d.shutdown().await;
}

#[tokio::test]
async fn full_mode_runs_a_shell_with_stdin() {
    let h = host(Duration::from_secs(5)).await;
    let (code, _a) = offer(&h, Mode::Full, Some(Answer::Approve));
    let c = client().await;
    assert!(
        join(&c, h.d.ticket().addr, &code, "laptop")
            .await
            .unwrap()
            .ok
    );
    let conn = c
        .endpoint()
        .connect(h.d.ticket().addr, StreamKind::Exec.alpn())
        .await
        .unwrap();
    let out = exec_on(
        conn,
        &ExecRequest::Shell("tr a-z A-Z; echo err >&2; exit 3".into()),
        b"hello",
    )
    .await
    .unwrap();
    assert_eq!(out.stdout, b"HELLO");
    assert_eq!(out.stderr, b"err\n");
    assert_eq!(out.code, Some(3));
    h.d.shutdown().await;
}

#[tokio::test]
async fn control_socket_status_and_pair() {
    let h = host(Duration::from_secs(5)).await;
    let sock = h.dir.ctl_socket();
    let listener = crate::ctl::bind(&sock).unwrap();
    tokio::spawn(crate::ctl::serve(h.d.clone(), listener));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let m = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
        assert_eq!(m, 0o600);
    }
    assert!(crate::ctl::bind(&sock).is_err(), "second daemon refused");
    let s2 = sock.clone();
    let st = tokio::task::spawn_blocking(move || {
        crate::ctl::request(&s2, &serde_json::json!({"op": "status"})).unwrap()
    })
    .await
    .unwrap();
    assert_eq!(st["node_id"], h.d.id().to_string());

    // `tunnel pair` through the socket: approve the request it relays.
    let s2 = sock.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let pairer = tokio::task::spawn_blocking(move || {
        let mut c = crate::ctl::Client::connect(&s2).unwrap();
        c.send(&serde_json::json!({"op": "pair", "mode": "read-only", "ttl": 60}))
            .unwrap();
        let first = c.recv().unwrap().unwrap();
        tx.send(first["code"].as_str().unwrap().to_string())
            .unwrap();
        let req = c.recv().unwrap().unwrap();
        assert_eq!(req["request"]["name"], "phone");
        assert_eq!(req["request"]["mode"], "read-only");
        c.send(&serde_json::json!({"approve": true})).unwrap();
    });
    let code = tokio::task::spawn_blocking(move || rx.recv().unwrap())
        .await
        .unwrap();
    let c = client().await;
    let r = join(&c, h.d.ticket().addr, &code, "phone").await.unwrap();
    assert!(r.ok, "{r:?}");
    assert_eq!(r.mode, Some(Mode::ReadOnly));
    pairer.await.unwrap();
    let s2 = sock.clone();
    tokio::task::spawn_blocking(move || {
        crate::ctl::request(&s2, &serde_json::json!({"op": "stop"})).unwrap()
    })
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(5), h.d.stopped())
        .await
        .unwrap();
}

/// A TCP echo server standing in for sshd: it greets first (as sshd sends
/// its banner), then echoes every byte back.
async fn echo_sshd() -> std::net::SocketAddr {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                use tokio::io::AsyncWriteExt;
                let _ = s.write_all(b"SSH-2.0-echo\r\n").await;
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    addr
}

/// Pairs a fresh client as `mode`.
async fn paired(h: &Host, mode: Mode) -> Tunnel {
    let (code, approver) = offer(h, mode, Some(Answer::Approve));
    let c = client().await;
    let r = join(&c, h.d.ticket().addr, &code, "dev").await.unwrap();
    assert!(r.ok, "{r:?}");
    approver.await.unwrap();
    c
}

#[tokio::test]
async fn ssh_proxy_reaches_the_local_sshd_for_full_devices_only() {
    let sshd = echo_sshd().await;
    let h = host_with(Duration::from_secs(10), |cfg| {
        cfg.ssh = true;
        cfg.ssh_addr = sshd;
    })
    .await;
    let ticket = h.d.ticket();

    // Full: the ProxyCommand stream carries bytes both ways.
    let c = paired(&h, Mode::Full).await;
    let conn = crate::client::dial_kind(&c, &ticket, StreamKind::Ssh)
        .await
        .unwrap();
    let (mut ssh_side, proxy_side) = tokio::io::duplex(64 * 1024);
    let (pr, pw) = tokio::io::split(proxy_side);
    let p = tokio::spawn(crate::client::proxy(conn.clone(), pr, pw));
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        ssh_side.write_all(b"hello sshd\n").await.unwrap();
        let want = b"SSH-2.0-echo\r\nhello sshd\n";
        let mut got = vec![0u8; want.len()];
        tokio::time::timeout(Duration::from_secs(10), ssh_side.read_exact(&mut got))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&got, want);
        ssh_side.shutdown().await.unwrap();
    }
    drop(ssh_side);
    tokio::time::timeout(Duration::from_secs(10), p)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(events(&h, "connect")
        .iter()
        .any(|e| e.kind.as_deref() == Some("ssh")));

    // Control: refused, and the proxy says why.
    let c = paired(&h, Mode::Control).await;
    let conn = crate::client::dial_kind(&c, &ticket, StreamKind::Ssh)
        .await
        .unwrap();
    let (ssh_side, proxy_side) = tokio::io::duplex(1024);
    let (pr, pw) = tokio::io::split(proxy_side);
    let err = tokio::time::timeout(Duration::from_secs(10), crate::client::proxy(conn, pr, pw))
        .await
        .unwrap()
        .unwrap_err();
    drop(ssh_side);
    assert!(format!("{err:#}").contains("needs mode full"), "{err:#}");
    h.d.shutdown().await;
}

#[tokio::test]
async fn ssh_proxy_refused_when_the_host_has_ssh_off() {
    let h = host(Duration::from_secs(10)).await;
    let c = paired(&h, Mode::Full).await;
    let conn = crate::client::dial_kind(&c, &h.d.ticket(), StreamKind::Ssh)
        .await
        .unwrap();
    let (_ssh_side, proxy_side) = tokio::io::duplex(1024);
    let (pr, pw) = tokio::io::split(proxy_side);
    let err = tokio::time::timeout(Duration::from_secs(10), crate::client::proxy(conn, pr, pw))
        .await
        .unwrap()
        .unwrap_err();
    assert!(format!("{err:#}").contains("ssh stream is off"), "{err:#}");
    h.d.shutdown().await;
}

/// A unix echo server at `path`.
async fn unix_echo(path: &std::path::Path) {
    let l = tokio::net::UnixListener::bind(path).unwrap();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = s.into_split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
}

async fn wait_gone(p: &std::path::Path) -> bool {
    for _ in 0..100 {
        if std::fs::symlink_metadata(p).is_err() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn fwd_reverse_socket_round_trip_and_cleanup() {
    use std::os::unix::fs::PermissionsExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("mcp");
    let sess = root.join("s1");
    std::fs::create_dir_all(&sess).unwrap();
    std::fs::set_permissions(&sess, std::fs::Permissions::from_mode(0o700)).unwrap();
    let local = t.path().join("local.sock");
    unix_echo(&local).await;
    let h = host_with(Duration::from_secs(10), |cfg| {
        cfg.fwd_root = Some(root.clone())
    })
    .await;
    let c = paired(&h, Mode::Control).await;
    let conn = crate::client::dial_kind(&c, &h.d.ticket(), StreamKind::Fwd)
        .await
        .unwrap();
    let f = crate::fwd::FwdClient::new(conn.clone());
    let remote = sess.join("sock");
    let remote_s = remote.to_str().unwrap();
    // A stale socket file is replaced (StreamLocalBindUnlink).
    drop(std::os::unix::net::UnixListener::bind(&remote).unwrap());
    f.forward(remote_s, &local).await.unwrap();
    let mode = std::fs::metadata(&remote).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let mut s = tokio::net::UnixStream::connect(&remote).await.unwrap();
    s.write_all(b"ping through iroh").await.unwrap();
    let mut got = [0u8; 17];
    tokio::time::timeout(Duration::from_secs(10), s.read_exact(&mut got))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&got, b"ping through iroh");
    drop(s);

    // Outside the root, a dir that is not 0700, a non-socket file: refused.
    let err = f.forward("/tmp/jg-fwd-x.sock", &local).await.unwrap_err();
    assert!(format!("{err:#}").contains("outside"), "{err:#}");
    let open = root.join("open");
    std::fs::create_dir_all(&open).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
    let err = f
        .forward(open.join("sock").to_str().unwrap(), &local)
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("0700"), "{err:#}");
    std::fs::write(sess.join("file"), b"keep").unwrap();
    let err = f
        .forward(sess.join("file").to_str().unwrap(), &local)
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("not a socket"), "{err:#}");
    assert_eq!(std::fs::read(sess.join("file")).unwrap(), b"keep");

    // Cancel removes the socket; so does closing the connection (detach).
    f.cancel(remote_s).await;
    assert!(wait_gone(&remote).await, "socket left after cancel");
    f.forward(remote_s, &local).await.unwrap();
    assert!(remote.exists());
    conn.close(CLOSE_DONE.into(), b"detach");
    assert!(wait_gone(&remote).await, "socket left after detach");

    // A host without a fwd root refuses fwd streams.
    let h2 = host(Duration::from_secs(10)).await;
    let c2 = paired(&h2, Mode::Full).await;
    let conn2 = crate::client::dial_kind(&c2, &h2.d.ticket(), StreamKind::Fwd)
        .await
        .unwrap();
    let f2 = crate::fwd::FwdClient::new(conn2);
    let err = f2.forward(remote_s, &local).await.unwrap_err();
    assert!(format!("{err:#}").contains("off on this host"), "{err:#}");
    h.d.shutdown().await;
    h2.d.shutdown().await;
}

#[tokio::test]
async fn drop_upload_through_the_daemon_for_control_devices() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let base = t.path().to_path_buf();
    let h = host_with(Duration::from_secs(10), |cfg| cfg.drop_base = Some(base)).await;
    let c = paired(&h, Mode::Control).await;
    let conn = crate::client::dial(&c, &h.d.ticket()).await.unwrap();
    let req = crate::client::command_request("jonggrang-drop dir");
    let out = exec_on(conn.clone(), &req, b"").await.unwrap();
    assert_eq!(out.code, Some(0), "{out:?}");
    let dir = String::from_utf8(out.stdout).unwrap().trim().to_string();
    assert!(dir.starts_with(t.path().to_str().unwrap()), "{dir}");
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);

    let file = format!("{dir}/abc123-shot.png");
    let req = crate::client::command_request(&format!("jonggrang-drop put '{file}'"));
    let out = exec_on(conn.clone(), &req, b"PNG bytes").await.unwrap();
    assert_eq!(out.code, Some(0), "{out:?}");
    assert_eq!(std::fs::read(&file).unwrap(), b"PNG bytes");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    // No overwrite, nothing outside the drop dir.
    let out = exec_on(conn.clone(), &req, b"again").await.unwrap();
    assert_eq!(out.code, Some(1));
    assert_eq!(std::fs::read(&file).unwrap(), b"PNG bytes");
    for bad in ["/etc/passwd-x", "../x", &format!("{dir}/../x")] {
        let out = exec_on(conn.clone(), &ExecRequest::DropPut(bad.into()), b"x")
            .await
            .unwrap();
        assert_eq!(out.code, Some(1), "{bad}");
    }
    h.d.shutdown().await;
}

/// A fake `jonggrang` for operator streams: prints its argv and the
/// device variable, then echoes stdin (one JSON-RPC line in, one out).
#[cfg(unix)]
fn fake_operator(dir: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join("fake-jonggrang");
    std::fs::write(
        &p,
        "#!/bin/sh\necho \"$*\"\necho \"device=$JG_TUNNEL_DEVICE\"\nexec cat\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[cfg(unix)]
#[tokio::test]
async fn operator_stream_runs_the_operator_server_in_the_device_mode() {
    use tokio::io::AsyncBufReadExt;
    let bin = tempfile::tempdir().unwrap();
    let exe = fake_operator(bin.path());
    let h = host_with(Duration::from_secs(10), |cfg| {
        cfg.exe = exe;
        cfg.operator_projects = vec!["/srv/p".into()];
    })
    .await;
    let ticket = h.d.ticket();
    for mode in [Mode::ReadOnly, Mode::Control, Mode::Full] {
        let c = paired(&h, mode).await;
        let conn = crate::client::dial_kind(&c, &ticket, StreamKind::Operator)
            .await
            .unwrap();
        let mut s = Tunnel::open_on(conn.clone(), StreamKind::Operator)
            .await
            .unwrap();
        s.send
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let mut r = BufReader::new(s.recv);
        let mut lines = Vec::new();
        for _ in 0..3 {
            let mut l = String::new();
            tokio::time::timeout(Duration::from_secs(10), r.read_line(&mut l))
                .await
                .unwrap()
                .unwrap();
            lines.push(l);
        }
        assert_eq!(
            lines[0].trim(),
            format!("mcp --operator --mode {mode} --project /srv/p")
        );
        let short = &c.id().to_string()[..10];
        assert_eq!(lines[1].trim(), format!("device=dev ({short})"));
        assert!(lines[2].contains("\"ping\""), "{lines:?}");
        s.send.finish().unwrap();
        conn.close(CLOSE_DONE.into(), b"done");
    }
    let ops = events(&h, "operator");
    assert_eq!(ops.len(), 3);
    assert_eq!(ops[0].mode.as_deref(), Some("read-only"));
    h.d.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn term_stream_needs_control_and_runs_in_a_pty() {
    use tokio::io::AsyncWriteExt;
    let h = host_with(Duration::from_secs(10), |cfg| {
        cfg.term_cmd = Some(vec![
            "sh".into(),
            "-c".into(),
            "stty size; read x; echo \"in:$x\"; exit 7".into(),
        ]);
    })
    .await;
    let ticket = h.d.ticket();

    // Read-only: refused at the connection, with the reason.
    let c = paired(&h, Mode::ReadOnly).await;
    let conn = crate::client::dial_kind(&c, &ticket, StreamKind::Term)
        .await
        .unwrap();
    let reason = tokio::time::timeout(Duration::from_secs(10), conn.closed())
        .await
        .unwrap();
    assert!(
        crate::client::describe_close(&reason).contains("needs mode control"),
        "{reason}"
    );

    // Control: a pty of the asked size, input, output and the exit status.
    let c = paired(&h, Mode::Control).await;
    let conn = crate::client::dial_kind(&c, &ticket, StreamKind::Term)
        .await
        .unwrap();
    let mut s = Tunnel::open_on(conn.clone(), StreamKind::Term)
        .await
        .unwrap();
    wire::write_json(
        &mut s.send,
        &TermRequest {
            cols: 90,
            rows: 33,
            session: None,
            term: None,
        },
    )
    .await
    .unwrap();
    wire::write_frame(&mut s.send, wire::TAG_DATA, b"abc\n")
        .await
        .unwrap();
    s.send.flush().await.unwrap();
    let mut text = Vec::new();
    let mut code = None;
    loop {
        let f = tokio::time::timeout(Duration::from_secs(10), wire::read_frame(&mut s.recv))
            .await
            .unwrap()
            .unwrap();
        match f {
            Some((wire::TAG_DATA, d)) => text.extend_from_slice(&d),
            Some((wire::TAG_EXIT, d)) => {
                code = Some(i32::from_be_bytes([d[0], d[1], d[2], d[3]]));
            }
            Some((t, d)) => panic!("frame {t}: {}", String::from_utf8_lossy(&d)),
            None => break,
        }
    }
    let text = String::from_utf8_lossy(&text);
    assert_eq!(code, Some(7), "{text}");
    assert!(text.contains("33 90"), "{text}");
    assert!(text.contains("in:abc"), "{text}");
    assert_eq!(events(&h, "term").len(), 1);
    conn.close(CLOSE_DONE.into(), b"done");
    h.d.shutdown().await;
}

/// Whether IPv4 multicast reaches this process: a datagram sent to an
/// administratively scoped group comes back to a socket that joined it.
/// Sandboxes and CI containers often have no multicast route.
fn multicast_works() -> std::result::Result<(), String> {
    use std::net::{Ipv4Addr, UdpSocket};
    let group = Ipv4Addr::new(239, 255, 74, 71);
    let rx = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
    rx.join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED)
        .map_err(|e| format!("join {group}: {e}"))?;
    rx.set_read_timeout(Some(Duration::from_millis(300)))
        .map_err(|e| e.to_string())?;
    let port = rx.local_addr().map_err(|e| e.to_string())?.port();
    let tx = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
    tx.set_multicast_loop_v4(true).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 16];
    for _ in 0..5 {
        tx.send_to(b"jg-mdns-probe", (group, port))
            .map_err(|e| format!("send to {group}: {e}"))?;
        if let Ok((n, _)) = rx.recv_from(&mut buf) {
            if &buf[..n] == b"jg-mdns-probe" {
                return Ok(());
            }
        }
    }
    Err("no multicast datagram came back".into())
}

/// A LAN endpoint (all interfaces, no relay, no n0 lookup).
fn lan(mdns: bool) -> Config {
    Config {
        relay: Relay::Disabled,
        mdns,
        ..Config::default()
    }
}

#[tokio::test]
async fn a_paired_device_finds_the_host_by_id_alone_over_mdns() {
    if let Err(why) = multicast_works() {
        eprintln!("skipping the mDNS test: multicast does not work here ({why})");
        return;
    }
    let h = host_with(Duration::from_secs(10), |c| {
        c.bind_addr = None;
        c.mdns = true;
    })
    .await;
    match h.d.status().mdns.as_str() {
        "on" => {}
        other => {
            eprintln!("skipping the mDNS test: local network discovery is {other}");
            h.d.shutdown().await;
            return;
        }
    }
    // Pair with the full ticket, discovery off on the device.
    let key = SecretKey::generate();
    let (code, approver) = offer(&h, Mode::Control, Some(Answer::Approve));
    let c = Tunnel::bind(key.clone(), lan(false)).await.unwrap();
    assert_eq!(c.mdns(), &crate::Mdns::Off);
    let r = join(&c, h.d.ticket().addr, &code, "dev").await.unwrap();
    assert!(r.ok, "{r:?}");
    approver.await.unwrap();
    c.close().await;

    // The endpoint id only: no addresses, no relay, no n0 DNS. A fresh
    // endpoint (the paired one remembers the host's addresses).
    let id_only = iroh::EndpointAddr::new(h.d.id());
    let c = Tunnel::bind(key.clone(), lan(false)).await.unwrap();
    assert!(
        tokio::time::timeout(
            Duration::from_secs(5),
            c.endpoint()
                .connect(id_only.clone(), StreamKind::Exec.alpn())
        )
        .await
        .map_or(true, |r| r.is_err()),
        "without discovery the id alone must not be enough"
    );
    c.close().await;

    // With discovery the same device finds the host on the LAN.
    let c = Tunnel::bind(key, lan(true)).await.unwrap();
    assert_eq!(c.mdns(), &crate::Mdns::On);
    let conn = tokio::time::timeout(
        Duration::from_secs(30),
        c.endpoint().connect(id_only, StreamKind::Exec.alpn()),
    )
    .await
    .expect("mDNS lookup timed out")
    .expect("connect by endpoint id over mDNS");
    let out = exec_on(conn.clone(), &argv(&["jonggrang", "status"]), b"")
        .await
        .unwrap();
    assert_eq!(out.code, Some(0), "{out:?}");
    assert_eq!(out.stdout, b"status\n");
    conn.close(VarInt::from_u32(0), b"bye");
    c.close().await;
    h.d.shutdown().await;
}

#[tokio::test]
async fn no_mdns_leaves_discovery_off() {
    let h = host(Duration::from_secs(10)).await;
    assert_eq!(h.d.status().mdns, "off");
    h.d.shutdown().await;
    let t = Tunnel::bind(SecretKey::generate(), lan(false))
        .await
        .unwrap();
    assert_eq!(t.mdns(), &crate::Mdns::Off);
    t.close().await;
}

mod fwdcp;
mod peers;
mod ports;

/// The pane stream over iroh: any mode may watch; the host runs the
/// operator's `--pane-stream` child with the request, copies its frames,
/// and kills it when the client finishes its side.
#[cfg(unix)]
#[tokio::test]
async fn pane_stream_runs_the_viewer_child_and_stops_it_with_the_client() {
    use std::os::unix::fs::PermissionsExt;
    let bin = tempfile::tempdir().unwrap();
    let exe = bin.path().join("fake-jonggrang");
    let out = bin.path().display().to_string();
    std::fs::write(
        &exe,
        format!(
            "#!/bin/sh\necho \"$*\" > {out}/argv\necho $$ > {out}/pid\n\
             printf '\\006\\000\\000\\000\\002{{}}'\nexec sleep 30\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let h = host_with(Duration::from_secs(10), |cfg| {
        cfg.exe = exe;
        cfg.operator_projects = vec!["/srv/p".into()];
    })
    .await;
    let ticket = h.d.ticket();
    let c = paired(&h, Mode::ReadOnly).await;

    // A bad pane id: refused by the host before any child runs.
    let conn = crate::client::dial_kind(&c, &ticket, StreamKind::Pane)
        .await
        .unwrap();
    let mut s = Tunnel::open_on(conn.clone(), StreamKind::Pane)
        .await
        .unwrap();
    wire::write_json(&mut s.send, &PaneRequest::new("a b"))
        .await
        .unwrap();
    let (tag, p) = tokio::time::timeout(Duration::from_secs(10), wire::read_frame(&mut s.recv))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(tag, wire::TAG_ERROR);
    assert!(String::from_utf8_lossy(&p).contains("bad pane id"));
    conn.close(CLOSE_DONE.into(), b"done");

    let conn = crate::client::dial_kind(&c, &ticket, StreamKind::Pane)
        .await
        .unwrap();
    let mut s = Tunnel::open_on(conn.clone(), StreamKind::Pane)
        .await
        .unwrap();
    wire::write_json(&mut s.send, &PaneRequest::new("w1:p2").scrollback_lines(7))
        .await
        .unwrap();
    let (tag, p) = tokio::time::timeout(Duration::from_secs(10), wire::read_frame(&mut s.recv))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!((tag, p.as_slice()), (wire::TAG_SNAPSHOT, &b"{}"[..]));
    let argv = std::fs::read_to_string(bin.path().join("argv")).unwrap();
    assert_eq!(
        argv.trim(),
        "mcp --operator --mode read-only --project /srv/p --pane-stream w1:p2 --pane-scrollback 7"
    );
    let pid = std::fs::read_to_string(bin.path().join("pid")).unwrap();
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(alive());
    // The client stops watching: the host ends the stream and the child.
    s.send.finish().unwrap();
    let end = tokio::time::timeout(Duration::from_secs(10), wire::read_frame(&mut s.recv))
        .await
        .unwrap();
    assert!(matches!(end, Ok(None) | Err(_)), "{end:?}");
    let t0 = std::time::Instant::now();
    while alive() && t0.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(), "the viewer child outlived its stream");
    conn.close(CLOSE_DONE.into(), b"done");
    let ev = events(&h, "pane");
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].mode.as_deref(), Some("read-only"));
    h.d.shutdown().await;
}

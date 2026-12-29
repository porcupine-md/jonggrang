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

//! `tunnel forward` and `tunnel cp` against an in-process daemon.

use super::*;
use crate::copy::{get, put};
use crate::portfwd::{bind_local, run, FwdEvent, Spec};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

/// A paired device in `mode`.
async fn paired(h: &Host, mode: Mode) -> Tunnel {
    let (code, approver) = offer(h, mode, Some(Answer::Approve));
    let c = client().await;
    let r = join(&c, h.d.ticket().addr, &code, "dev").await.unwrap();
    assert!(r.ok, "{r:?}");
    approver.await.unwrap();
    c
}

/// An echo server on 127.0.0.1; its port.
async fn echo() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    port
}

async fn round_trip(port: u16, msg: &[u8]) -> Vec<u8> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(msg).await.unwrap();
    let mut buf = vec![0u8; msg.len()];
    tokio::time::timeout(Duration::from_secs(10), s.read_exact(&mut buf))
        .await
        .expect("echo timed out")
        .unwrap();
    buf
}

fn spec(port: u16, host_port: u16) -> Spec {
    Spec {
        bind: "127.0.0.1".into(),
        port,
        host: "127.0.0.1".into(),
        host_port,
    }
}

type Events = mpsc::UnboundedReceiver<FwdEvent>;

fn sink() -> (Arc<dyn Fn(FwdEvent) + Send + Sync>, Events) {
    let (tx, rx) = mpsc::unbounded_channel();
    (
        Arc::new(move |e| {
            let _ = tx.send(e);
        }),
        rx,
    )
}

/// The next event `pick` takes, within 30 s.
async fn wait_for<T>(rx: &mut Events, mut pick: impl FnMut(&FwdEvent) -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let e = rx.recv().await.expect("forward ended");
            if let Some(t) = pick(&e) {
                return t;
            }
        }
    })
    .await
    .expect("no such forward event")
}

#[tokio::test]
async fn forward_local_remote_and_reconnect_after_a_restart() {
    let h = host(Duration::from_secs(10)).await;
    let c = paired(&h, Mode::Control).await;
    let target = echo().await;
    let local = bind_local(&[spec(0, target)]).await.unwrap();
    let lport = local[0].1.local_addr().unwrap().port();
    let (ev, mut rx) = sink();
    let fwd = tokio::spawn(run(c, h.d.ticket(), local, vec![spec(0, target)], ev));
    let rport = wait_for(&mut rx, |e| match e {
        FwdEvent::RemoteListening { port, .. } => Some(*port),
        _ => None,
    })
    .await;
    wait_for(&mut rx, |e| matches!(e, FwdEvent::Connected).then_some(())).await;
    // -L: laptop port -> host's target.
    assert_eq!(round_trip(lport, b"over -L").await, b"over -L");
    // -R: host port -> laptop's target (both are this machine here).
    assert_eq!(round_trip(rport, b"over -R").await, b"over -R");
    let logged = events(&h, "forward");
    assert!(logged
        .iter()
        .any(|e| e.reason.as_deref().unwrap_or("").contains("-L to")));
    assert!(logged
        .iter()
        .any(|e| e.reason.as_deref().unwrap_or("").contains("-R on")));

    // The daemon restarts on the same address: the forward comes back.
    let mut cfg = h.d.config().clone();
    cfg.bind_addr = h.d.ticket().addr.ip_addrs().next().copied();
    let Host { _t: _keep, d, .. } = h;
    d.shutdown().await;
    // Drop our handle so the endpoint (and its port) goes.
    drop(d);
    wait_for(&mut rx, |e| {
        matches!(e, FwdEvent::Lost { .. }).then_some(())
    })
    .await;
    // The old endpoint may hold the port for a moment.
    let mut tries = 0;
    let d2 = loop {
        match Daemon::start(cfg.clone()).await {
            Ok(d) => break d,
            Err(e) if tries < 50 => {
                tries += 1;
                eprintln!("restart {:?}: {e:#}", cfg.bind_addr);
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            Err(e) => panic!("restart on the same port: {e:#}"),
        }
    };
    wait_for(&mut rx, |e| matches!(e, FwdEvent::Connected).then_some(())).await;
    assert_eq!(round_trip(lport, b"again").await, b"again");
    fwd.abort();
    d2.shutdown().await;
}

#[tokio::test]
async fn forward_policy_refusals() {
    let h = host(Duration::from_secs(10)).await;
    // control: a LAN target is refused per stream (the forward keeps running).
    let c = paired(&h, Mode::Control).await;
    let lan = Spec {
        host: "10.255.255.1".into(),
        ..spec(0, 80)
    };
    let local = bind_local(&[lan]).await.unwrap();
    let lport = local[0].1.local_addr().unwrap().port();
    let (ev, mut rx) = sink();
    let fwd = tokio::spawn(run(c, h.d.ticket(), local, vec![], ev));
    wait_for(&mut rx, |e| matches!(e, FwdEvent::Connected).then_some(())).await;
    let _s = TcpStream::connect(("127.0.0.1", lport)).await.unwrap();
    let why = wait_for(&mut rx, |e| match e {
        FwdEvent::Failed { why, .. } => Some(why.clone()),
        _ => None,
    })
    .await;
    assert!(why.contains("--forward-allow"), "{why}");
    fwd.abort();
    // -R on a non-loopback address needs --forward-allow-bind: fatal at start.
    let c = paired(&h, Mode::Control).await;
    let wide = Spec {
        bind: "0.0.0.0".into(),
        ..spec(0, 80)
    };
    let (ev, _rx) = sink();
    let err = tokio::time::timeout(
        Duration::from_secs(30),
        run(c, h.d.ticket(), vec![], vec![wide], ev),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert!(err.to_string().contains("forward-allow-bind"), "{err:#}");
    // read-only: refused.
    let c = paired(&h, Mode::ReadOnly).await;
    let (ev, _rx) = sink();
    let err = tokio::time::timeout(
        Duration::from_secs(30),
        run(c, h.d.ticket(), vec![], vec![spec(0, 80)], ev),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert!(err.to_string().contains("-R"), "{err:#}");
    assert!(!events(&h, "refuse").is_empty());
    h.d.shutdown().await;
}

#[tokio::test]
async fn cp_both_ways_and_its_refusals() {
    let proj = tempfile::tempdir().unwrap();
    let drops = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let (pp, dp) = (proj.path().to_path_buf(), drops.path().to_path_buf());
    let h = host_with(Duration::from_secs(10), move |c| {
        c.operator_projects = vec![pp];
        c.drop_base = Some(dp);
    })
    .await;
    let c = paired(&h, Mode::Control).await;
    let conn = crate::client::dial(&c, &h.d.ticket()).await.unwrap();
    let mut quiet = |_: u64| {};
    let root = std::fs::canonicalize(proj.path()).unwrap();
    let host_path = |rel: &str| root.join(rel).display().to_string();

    // A binary file laptop -> host, mode bits kept.
    let blob: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 256) as u8).collect();
    let src = local.path().join("blob.bin");
    std::fs::write(&src, &blob).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o750)).unwrap();
    }
    let dest = host_path("blob.bin");
    let s = put(conn.clone(), &src, &dest, false, false, &mut quiet)
        .await
        .unwrap();
    assert_eq!(s.bytes, blob.len() as u64);
    assert_eq!(std::fs::read(root.join("blob.bin")).unwrap(), blob);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let m = std::fs::metadata(root.join("blob.bin"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(m & 0o777, 0o750);
    }
    // Not overwritten without force; overwritten with it.
    let err = put(conn.clone(), &src, &dest, false, false, &mut quiet)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("force"), "{err:#}");
    put(conn.clone(), &src, &dest, false, true, &mut quiet)
        .await
        .unwrap();

    // Host -> laptop, into a dir.
    let back = local.path().join("back");
    std::fs::create_dir(&back).unwrap();
    get(conn.clone(), &dest, &back, false, false, &mut quiet)
        .await
        .unwrap();
    assert_eq!(std::fs::read(back.join("blob.bin")).unwrap(), blob);
    let err = get(conn.clone(), &dest, &back, false, false, &mut quiet)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("force"), "{err:#}");

    // Recursive both ways.
    std::fs::create_dir_all(root.join("tree/sub")).unwrap();
    std::fs::write(root.join("tree/sub/a.txt"), b"a").unwrap();
    get(
        conn.clone(),
        &host_path("tree"),
        &back,
        true,
        false,
        &mut quiet,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(back.join("tree/sub/a.txt")).unwrap(), b"a");

    // Protected files: directly, through a symlink, and outside the roots.
    std::fs::write(root.join(".env"), b"SECRET=1").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join(".env"), root.join("innocent")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc", root.join("escape")).unwrap();
    let mut refused = vec![".env"];
    if cfg!(unix) {
        refused.extend(["innocent", "escape/hostname"]);
    }
    for rel in refused {
        let r = get(
            conn.clone(),
            &host_path(rel),
            &back,
            false,
            true,
            &mut quiet,
        )
        .await;
        assert!(r.is_err(), "{rel} was copied");
    }
    let r = put(
        conn.clone(),
        &src,
        &host_path(".env"),
        false,
        true,
        &mut quiet,
    )
    .await;
    assert!(r.is_err(), "wrote over .env");
    assert_eq!(std::fs::read(root.join(".env")).unwrap(), b"SECRET=1");
    let r = put(
        conn.clone(),
        &src,
        "/tmp/never-here.bin",
        false,
        true,
        &mut quiet,
    )
    .await;
    assert!(r.is_err(), "wrote outside the roots");
    assert!(!events(&h, "cp").is_empty());
    conn.close(VarInt::from_u32(0), b"bye");

    // read-only devices copy nothing.
    let ro = paired(&h, Mode::ReadOnly).await;
    let conn = crate::client::dial(&ro, &h.d.ticket()).await.unwrap();
    let err = get(conn.clone(), &dest, &back, false, true, &mut quiet)
        .await
        .unwrap_err();
    let err = err.to_string();
    assert!(
        err.contains("read-only") || err.contains("need mode control or full"),
        "{err}"
    );
    h.d.shutdown().await;
}

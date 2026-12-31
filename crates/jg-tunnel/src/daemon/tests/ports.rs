//! The daemon keeps its UDP port across restarts (`ports.json`).

use super::*;

fn v4_port(d: &Daemon) -> u16 {
    Ports::of(&d.inner.tunnel.endpoint().bound_sockets()).v4
}

/// Stops the daemon and drops every handle, so its socket goes.
async fn stop(h: Host) -> (tempfile::TempDir, DaemonConfig) {
    let Host { _t: keep, d, .. } = h;
    let cfg = d.config().clone();
    d.shutdown().await;
    drop(d);
    (keep, cfg)
}

#[tokio::test]
async fn a_restart_binds_the_saved_port_again() {
    let h = host(Duration::from_secs(5)).await;
    let port = v4_port(&h.d);
    let path = h.dir.ports();
    assert_eq!(Ports::load(&path).v4, port, "saved next to host.key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let (_keep, cfg) = stop(h).await;
    let d = Daemon::start(cfg).await.unwrap();
    assert_eq!(v4_port(&d), port, "the restarted daemon keeps its port");
    d.shutdown().await;
}

#[tokio::test]
async fn a_taken_saved_port_falls_back_to_a_new_one() {
    let h = host(Duration::from_secs(5)).await;
    let port = v4_port(&h.d);
    let dir = h.dir.clone();
    let (_keep, cfg) = stop(h).await;
    // Someone else takes the port while the daemon is down.
    let mut squat = None;
    for _ in 0..50 {
        match std::net::UdpSocket::bind(("127.0.0.1", port)) {
            Ok(s) => {
                squat = Some(s);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
    let _squat = squat.expect("take the old port");
    let d = Daemon::start(cfg).await.unwrap();
    let new = v4_port(&d);
    assert_ne!(new, port);
    assert_eq!(Ports::load(&dir.ports()).v4, new, "the new port is saved");
    let logged = read_log(&dir.log(), None).unwrap();
    assert!(logged
        .iter()
        .any(|e| e.event == "port" && e.reason.as_deref().unwrap_or("").contains("is taken")));
    d.shutdown().await;
}

#[tokio::test]
async fn an_explicit_port_that_is_taken_is_an_error() {
    let squat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = squat.local_addr().unwrap().port();
    let t = tempfile::tempdir().unwrap();
    let mut cfg = DaemonConfig::new(TunnelDir::new(t.path().join("tunnel")));
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.port = Some(port);
    let err = match Daemon::start(cfg).await {
        Ok(_) => panic!("bound a taken port"),
        Err(e) => format!("{e:#}"),
    };
    assert!(err.contains("--port"), "{err}");
}

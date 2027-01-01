//! The lite transport against the real daemon, in one process (relays off,
//! lite on 127.0.0.1:0).

use super::*;
use crate::daemon::{Answer, DaemonConfig};
use crate::mode::Mode;
use crate::store::{read_log, Devices, TunnelDir};
use crate::Relay;
use jonggrang_sdk_core::lite::ed25519_public;
use std::path::PathBuf;

struct Host {
    _t: tempfile::TempDir,
    _bin: tempfile::TempDir,
    d: Daemon,
    dir: TunnelDir,
    addr: SocketAddr,
}

impl Host {
    fn id(&self) -> [u8; 32] {
        *self.d.id().as_bytes()
    }
}

/// A fake `jonggrang` for operator streams: prints its argv, then echoes
/// stdin.
fn fake_operator(dir: &std::path::Path) -> PathBuf {
    let p = dir.join("fake-jonggrang");
    jg_core::testexec::write_executable(&p, "#!/bin/sh\necho \"$*\"\nexec cat\n");
    p
}

async fn host() -> Host {
    host_with(|_| {}).await
}

async fn host_with(f: impl FnOnce(&mut DaemonConfig)) -> Host {
    let t = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let dir = TunnelDir::new(t.path().join("tunnel"));
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.approve_timeout = Duration::from_secs(10);
    cfg.exe = fake_operator(bin.path());
    cfg.lite = vec!["127.0.0.1:0".parse().unwrap()];
    f(&mut cfg);
    let d = Daemon::start(cfg).await.unwrap();
    let addr = d.lite_addrs()[0];
    assert_ne!(addr.port(), 0);
    Host {
        _t: t,
        _bin: bin,
        d,
        dir,
        addr,
    }
}

fn hex(seed: &[u8; 32]) -> String {
    data_encoding::HEXLOWER.encode(&ed25519_public(seed))
}

fn events(h: &Host, kind: &str) -> Vec<Event> {
    read_log(&h.dir.log(), None)
        .unwrap()
        .into_iter()
        .filter(|e| e.event == kind)
        .collect()
}

/// Pairs a fresh device key over lite (`websocket` or TCP) as `mode`.
async fn pair(h: &Host, mode: Mode, websocket: bool) -> [u8; 32] {
    let mut o = h.d.offer_pair(mode, None, Duration::from_secs(60));
    let code = o.code.clone();
    let approver = tokio::spawn(async move {
        let a = o.requests.recv().await.unwrap();
        let name = a.name.clone();
        a.answer(Answer::Approve);
        name
    });
    let seed = random_bytes();
    let mut c = LiteClient::dial(h.addr, websocket, &seed, &h.id(), StreamKind::Pair)
        .await
        .unwrap();
    c.send(format!("{{\"code\":\"{code}\",\"name\":\"esp32\\u0007\"}}\n").as_bytes())
        .await
        .unwrap();
    let mut pending = Vec::new();
    let line = c.read_line(&mut pending).await.unwrap();
    let reply: PairReply = serde_json::from_str(&line).unwrap();
    assert!(reply.ok, "{reply:?}");
    assert_eq!(reply.mode, Some(mode));
    assert_eq!(approver.await.unwrap(), "esp32");
    c.close().await;
    let devices = Devices::load(&h.dir.devices()).unwrap();
    let dev = devices
        .get(&hex(&seed))
        .expect("device saved under its hex id");
    assert_eq!((dev.name.as_str(), dev.mode), ("esp32", mode));
    seed
}

const PING: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n";

#[tokio::test]
async fn lite_pair_connect_operator_and_revoke_over_tcp_and_websocket() {
    let h = host().await;
    for websocket in [false, true] {
        let seed = pair(&h, Mode::Control, websocket).await;
        let mut c = LiteClient::dial(h.addr, websocket, &seed, &h.id(), StreamKind::Operator)
            .await
            .unwrap();
        c.send(PING).await.unwrap();
        let mut pending = Vec::new();
        let argv = c.read_line(&mut pending).await.unwrap();
        assert_eq!(argv, "mcp --operator --mode control");
        let echo = c.read_line(&mut pending).await.unwrap();
        assert!(echo.contains("\"ping\""), "{echo}");
        // A large message crosses several records both ways.
        let big = format!("{}\n", "x".repeat(100_000));
        c.send(big.as_bytes()).await.unwrap();
        let back = c.read_line(&mut pending).await.unwrap();
        assert_eq!(back.len(), 100_000);
        let st = h.d.status();
        assert!(st
            .connections
            .iter()
            .any(|x| x.transport == "lite" && x.device == hex(&seed)));

        // Revoke: the live lite connection gets a close record, code 2.
        let path = h.dir.devices();
        let mut devices = Devices::load(&path).unwrap();
        devices.remove(&hex(&seed)).unwrap();
        devices.save(&path).unwrap();
        h.d.reload().unwrap();
        let got = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match c.recv().await.unwrap() {
                    Received::Data(_) => continue,
                    other => return other,
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(got, Received::Close(2, "revoked by the host".into()));
        // And it cannot come back.
        let err = LiteClient::dial(h.addr, websocket, &seed, &h.id(), StreamKind::Operator)
            .await
            .err()
            .unwrap();
        assert!(format!("{err:#}").contains("not paired"), "{err:#}");
    }
    let connects = events(&h, "connect");
    assert_eq!(connects.len(), 2);
    assert!(connects[0]
        .reason
        .as_deref()
        .unwrap()
        .starts_with("lite from"));
    assert_eq!(events(&h, "pair").len(), 2);
    assert_eq!(events(&h, "operator").len(), 2);
    h.d.shutdown().await;
}

#[tokio::test]
async fn wrong_keys_are_refused() {
    let h = host().await;
    // An unpaired device key: a refusal in the handshake reply.
    let stranger = random_bytes();
    let err = LiteClient::dial(h.addr, false, &stranger, &h.id(), StreamKind::Operator)
        .await
        .err()
        .unwrap();
    assert!(format!("{err:#}").contains("not paired"), "{err:#}");
    // The wrong host key: the host cannot decrypt the hello and drops it.
    let seed = pair(&h, Mode::Full, false).await;
    let other_host = ed25519_public(&random_bytes());
    let err = LiteClient::dial(h.addr, true, &seed, &other_host, StreamKind::Operator)
        .await
        .err()
        .unwrap();
    assert!(format!("{err:#}").contains("closed"), "{err:#}");
    // Kinds lite does not serve, even for a full device.
    for kind in [StreamKind::Exec, StreamKind::Ssh, StreamKind::Candi] {
        let err = LiteClient::dial(h.addr, false, &seed, &h.id(), kind)
            .await
            .err()
            .unwrap();
        assert!(
            format!("{err:#}").contains("not served on the lite transport"),
            "{err:#}"
        );
    }
    let refused = events(&h, "refuse");
    assert!(refused
        .iter()
        .any(|e| e.reason.as_deref().unwrap().contains("handshake from")));
    assert!(refused
        .iter()
        .any(|e| e.device.as_deref() == Some(hex(&stranger).as_str())));
    // A plain HTTP request on another path: 404, no handshake.
    let mut s = TcpStream::connect(h.addr).await.unwrap();
    s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).await.unwrap();
    assert!(resp.starts_with("HTTP/1.1 404"), "{resp}");
    h.d.shutdown().await;
}

#[tokio::test]
async fn a_replayed_handshake_is_dropped() {
    let h = host().await;
    let seed = pair(&h, Mode::Control, false).await;
    let c = LiteClient::dial(h.addr, false, &seed, &h.id(), StreamKind::Operator)
        .await
        .unwrap();
    let hello = c.hello.clone();
    c.close().await;
    for websocket in [false, true] {
        let (mut r, mut w) = connect_raw(h.addr, websocket).await.unwrap();
        w.send(&hello).await.unwrap();
        let got = tokio::time::timeout(Duration::from_secs(10), r.next())
            .await
            .unwrap();
        assert!(
            matches!(got, Ok(None) | Err(_)),
            "no reply to a replay: {got:?}"
        );
    }
    let replays = events(&h, "refuse")
        .into_iter()
        .filter(|e| e.reason.as_deref().unwrap().contains("replayed handshake"))
        .count();
    assert_eq!(replays, 2);
    h.d.shutdown().await;
}

#[tokio::test]
async fn read_only_devices_get_a_read_only_operator_and_no_term() {
    let h = host().await;
    let seed = pair(&h, Mode::ReadOnly, true).await;
    let mut c = LiteClient::dial(h.addr, true, &seed, &h.id(), StreamKind::Operator)
        .await
        .unwrap();
    c.send(PING).await.unwrap();
    let mut pending = Vec::new();
    // The operator server runs in read-only mode: it refuses write tools.
    assert_eq!(
        c.read_line(&mut pending).await.unwrap(),
        "mcp --operator --mode read-only"
    );
    c.close().await;
    let err = LiteClient::dial(h.addr, true, &seed, &h.id(), StreamKind::Term)
        .await
        .err()
        .unwrap();
    assert!(format!("{err:#}").contains("needs mode control"), "{err:#}");
    // Shutdown closes live lite connections with code 4.
    let mut c = LiteClient::dial(h.addr, false, &seed, &h.id(), StreamKind::Operator)
        .await
        .unwrap();
    c.send(PING).await.unwrap();
    c.read_line(&mut Vec::new()).await.unwrap();
    h.d.shutdown().await;
    let got = loop {
        match c.recv().await.unwrap() {
            Received::Data(_) => continue,
            other => break other,
        }
    };
    assert_eq!(got, Received::Close(4, "host daemon stopped".into()));
}

/// One device key, paired over iroh, connects over lite as the same device
/// (devices.json key = iroh EndpointId string = lite device id), and back.
#[tokio::test]
async fn a_device_paired_over_iroh_is_the_same_device_over_lite() {
    let h = host().await;
    let seed = random_bytes();
    let key = iroh::SecretKey::from_bytes(&seed);
    assert_eq!(key.public().to_string(), hex(&seed));
    assert_eq!(device_key(&ed25519_public(&seed)), hex(&seed));

    let mut o = h.d.offer_pair(Mode::Control, None, Duration::from_secs(60));
    let code = o.code.clone();
    let approver = tokio::spawn(async move {
        o.requests.recv().await.unwrap().answer(Answer::Approve);
    });
    let t = crate::Tunnel::bind(
        key.clone(),
        crate::Config {
            relay: Relay::Disabled,
            accept: vec![],
            address_lookup: false,
            mdns: false,
            bind_addr: Some("127.0.0.1:0".parse().unwrap()),
        },
    )
    .await
    .unwrap();
    let r = crate::daemon::join(&t, h.d.ticket().addr, &code, "iroh-dev")
        .await
        .unwrap();
    assert!(r.ok, "{r:?}");
    approver.await.unwrap();
    let devices = Devices::load(&h.dir.devices()).unwrap();
    assert!(devices.get(&key.public().to_string()).is_some());

    // The same key over lite: found, in the mode it was paired with.
    let mut c = LiteClient::dial(h.addr, false, &seed, &h.id(), StreamKind::Operator)
        .await
        .unwrap();
    c.send(PING).await.unwrap();
    assert_eq!(
        c.read_line(&mut Vec::new()).await.unwrap(),
        "mcp --operator --mode control"
    );
    assert!(h
        .d
        .status()
        .connections
        .iter()
        .any(|x| x.transport == "lite" && x.device == key.public().to_string()));
    c.close().await;

    // And a device paired over lite is known to iroh under the same id.
    let seed2 = pair(&h, Mode::ReadOnly, false).await;
    let id2 = iroh::SecretKey::from_bytes(&seed2).public().to_string();
    assert_eq!(h.d.device(&id2).map(|d| d.mode), Some(Mode::ReadOnly));
}

#[test]
fn replay_window_and_private_ranges() {
    let mut r = Replay::default();
    let t = Instant::now();
    assert!(r.fresh([1; 32], t));
    assert!(!r.fresh([1; 32], t + Duration::from_secs(1)));
    assert!(r.fresh([2; 32], t));
    assert!(r.fresh([1; 32], t + REPLAY_WINDOW + Duration::from_secs(1)));
    for (ip, private) in [
        ("192.168.1.5", true),
        ("10.0.0.1", true),
        ("172.20.0.1", true),
        ("100.101.1.1", true),
        ("127.0.0.1", true),
        ("fd7a:115c:a1e0::1", true),
        ("8.8.8.8", false),
        ("100.128.0.1", false),
        ("2001:db8::1", false),
    ] {
        assert_eq!(is_private(ip.parse().unwrap()), private, "{ip}");
    }
}

#[test]
fn websocket_accept_matches_rfc6455() {
    assert_eq!(
        ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

/// Reads data records until the host closes; the bytes and the close.
async fn read_to_close(c: &mut LiteClient) -> (Vec<u8>, Received) {
    let mut data = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match c.recv().await.unwrap() {
                Received::Data(d) => data.extend_from_slice(&d),
                other => return other,
            }
        }
    })
    .await
    .unwrap();
    (data, end)
}

/// Splits stream bytes into `[tag u8][len u32 BE][payload]` frames.
async fn frames(mut b: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut v = Vec::new();
    while let Some(f) = wire::read_frame(&mut b).await.unwrap() {
        v.push(f);
    }
    v
}

/// The term stream over lite (TCP and WebSocket): the same pty handler as
/// iroh, with size, input, output and exit status; control or full only.
#[cfg(unix)]
#[tokio::test]
async fn term_stream_over_lite_runs_in_a_pty() {
    let h = host_with(|cfg| {
        cfg.term_cmd = Some(vec![
            "sh".into(),
            "-c".into(),
            "stty size; read x; echo \"in:$x\"; exit 7".into(),
        ]);
    })
    .await;
    for websocket in [false, true] {
        let seed = pair(&h, Mode::Control, websocket).await;
        let mut c = LiteClient::dial(h.addr, websocket, &seed, &h.id(), StreamKind::Term)
            .await
            .unwrap();
        let mut req = serde_json::to_vec(&crate::wire::TermRequest {
            cols: 90,
            rows: 33,
            session: None,
            term: None,
        })
        .unwrap();
        req.push(b'\n');
        c.send(&req).await.unwrap();
        let mut input = Vec::new();
        wire::write_frame(&mut input, wire::TAG_DATA, b"abc\n")
            .await
            .unwrap();
        c.send(&input).await.unwrap();
        let (data, end) = read_to_close(&mut c).await;
        assert_eq!(end, Received::Close(CLOSE_DONE, "done".into()));
        let mut text = Vec::new();
        let mut code = None;
        for (tag, d) in frames(&data).await {
            match tag {
                wire::TAG_DATA => text.extend_from_slice(&d),
                wire::TAG_EXIT => code = Some(i32::from_be_bytes([d[0], d[1], d[2], d[3]])),
                t => panic!("frame {t}: {}", String::from_utf8_lossy(&d)),
            }
        }
        let text = String::from_utf8_lossy(&text);
        assert_eq!(code, Some(7), "{text}");
        assert!(text.contains("33 90"), "{text}");
        assert!(text.contains("in:abc"), "{text}");
    }
    assert_eq!(events(&h, "term").len(), 2);
    let connects = events(&h, "connect");
    assert!(connects.iter().any(|e| e.kind.as_deref() == Some("term")
        && e.reason.as_deref().unwrap_or("").starts_with("lite")));
    h.d.shutdown().await;
}

/// The pane stream over lite: any mode may watch; the host runs the
/// operator's `--pane-stream` child, copies its frames, and ends it when
/// the device closes.
#[cfg(unix)]
#[tokio::test]
async fn pane_stream_over_lite_runs_the_viewer_child() {
    let bin = tempfile::tempdir().unwrap();
    let exe = bin.path().join("fake-jonggrang");
    let out = bin.path().display().to_string();
    jg_core::testexec::write_executable(
        &exe,
        format!(
            "#!/bin/sh\necho \"$*\" > {out}/argv\necho $$ > {out}/pid\n\
             printf '\\006\\000\\000\\000\\002{{}}'\nexec sleep 30\n"
        ),
    );
    let h = host_with(|cfg| cfg.exe = exe).await;
    let seed = pair(&h, Mode::ReadOnly, true).await;

    // A bad pane id: an error frame, then the host closes.
    let mut c = LiteClient::dial(h.addr, true, &seed, &h.id(), StreamKind::Pane)
        .await
        .unwrap();
    c.send(b"{\"pane\":\"a b\"}\n").await.unwrap();
    let (data, end) = read_to_close(&mut c).await;
    assert_eq!(end, Received::Close(CLOSE_DONE, "done".into()));
    let f = frames(&data).await;
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].0, wire::TAG_ERROR);
    assert!(String::from_utf8_lossy(&f[0].1).contains("bad pane id"));

    let mut c = LiteClient::dial(h.addr, false, &seed, &h.id(), StreamKind::Pane)
        .await
        .unwrap();
    c.send(b"{\"pane\":\"w1:p2\",\"scrollback_lines\":7}\n")
        .await
        .unwrap();
    let mut data = Vec::new();
    while data.len() < 7 {
        match tokio::time::timeout(Duration::from_secs(10), c.recv())
            .await
            .unwrap()
            .unwrap()
        {
            Received::Data(d) => data.extend_from_slice(&d),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        frames(&data).await,
        vec![(wire::TAG_SNAPSHOT, b"{}".to_vec())]
    );
    let argv = std::fs::read_to_string(bin.path().join("argv")).unwrap();
    assert_eq!(
        argv.trim(),
        "mcp --operator --mode read-only --pane-stream w1:p2 --pane-scrollback 7"
    );
    assert!(h
        .d
        .status()
        .connections
        .iter()
        .any(|x| x.transport == "lite" && x.kind == StreamKind::Pane.name()));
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
    // The device closes: the host ends the child.
    c.close().await;
    let t0 = Instant::now();
    while alive() && t0.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(), "the viewer child outlived its stream");
    let ev = events(&h, "pane");
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].mode.as_deref(), Some("read-only"));
    h.d.shutdown().await;
}

/// Reads records until `done` says the collected bytes per stream are
/// enough (10 s at most).
async fn collect(
    c: &mut LiteClient,
    got: &mut HashMap<u32, Vec<u8>>,
    done: impl Fn(&HashMap<u32, Vec<u8>>) -> bool,
) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !done(got) {
            match c.recv().await.unwrap() {
                Received::Data(d) => got.entry(0).or_default().extend_from_slice(&d),
                Received::StreamData(id, d) => got.entry(id).or_default().extend_from_slice(&d),
                Received::Opened(id) => {
                    got.entry(id).or_default();
                }
                other => panic!("{other:?}"),
            }
        }
    })
    .await
    .unwrap();
}

fn lines(b: &[u8]) -> usize {
    b.iter().filter(|x| **x == b'\n').count()
}

/// A multiplexed lite connection: the operator channel plus two pane
/// streams; closing one pane ends only its viewer child, while the
/// operator and the other pane keep working. A refused open closes only
/// that stream.
#[cfg(unix)]
#[tokio::test]
async fn mux_closes_one_stream_and_keeps_the_rest() {
    let bin = tempfile::tempdir().unwrap();
    let exe = bin.path().join("fake-jonggrang");
    let out = bin.path().display().to_string();
    jg_core::testexec::write_executable(
        &exe,
        format!(
            "#!/bin/sh\ncase \"$*\" in\n*--pane-stream*)\n  p=$(echo \"$*\" | sed 's/.*--pane-stream \\([^ ]*\\).*/\\1/')\n  \
             echo $$ > {out}/pid-$p\n  printf '\\006\\000\\000\\000\\002{{}}'\n  exec sleep 30;;\n\
             *) echo \"$*\"; exec cat;;\nesac\n"
        ),
    );
    let h = host_with(|cfg| cfg.exe = exe).await;
    for websocket in [false, true] {
        let seed = pair(&h, Mode::Control, websocket).await;
        let mut c = LiteClient::dial_mux(h.addr, websocket, &seed, &h.id(), StreamKind::Operator)
            .await
            .unwrap();
        assert!(c.mux(), "the host grants multiplexing to device streams");
        let (p1, p2) = (format!("w{websocket}:p1"), format!("w{websocket}:p2"));
        c.send(PING).await.unwrap();
        c.open(1, StreamKind::Pane).await.unwrap();
        c.send_to(1, format!("{{\"pane\":\"{p1}\"}}\n").as_bytes())
            .await
            .unwrap();
        c.open(2, StreamKind::Pane).await.unwrap();
        c.send_to(2, format!("{{\"pane\":\"{p2}\"}}\n").as_bytes())
            .await
            .unwrap();
        let mut got = HashMap::new();
        collect(&mut c, &mut got, |g| {
            g.get(&0).is_some_and(|b| lines(b) >= 2)
                && g.get(&1).is_some_and(|b| b.len() >= 7)
                && g.get(&2).is_some_and(|b| b.len() >= 7)
        })
        .await;
        let op = String::from_utf8_lossy(&got[&0]).to_string();
        assert!(op.starts_with("mcp --operator --mode control\n"), "{op}");
        assert!(op.contains("\"ping\""), "{op}");
        for id in [1, 2] {
            assert_eq!(
                frames(&got[&id]).await,
                vec![(wire::TAG_SNAPSHOT, b"{}".to_vec())]
            );
        }
        let mine = |h: &Host| {
            h.d.status()
                .connections
                .iter()
                .filter(|x| x.transport == "lite" && x.device == hex(&seed))
                .count()
        };
        assert_eq!(mine(&h), 3);
        let pid = |p: &str| {
            std::fs::read_to_string(bin.path().join(format!("pid-{p}")))
                .unwrap()
                .trim()
                .to_string()
        };
        let alive = |pid: &str| {
            std::process::Command::new("kill")
                .args(["-0", pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        let (pid1, pid2) = (pid(&p1), pid(&p2));
        assert!(alive(&pid1) && alive(&pid2));

        // Close pane 1 alone: its child ends, nothing else does.
        c.close_stream(1).await.unwrap();
        let t0 = Instant::now();
        while alive(&pid1) && t0.elapsed() < Duration::from_secs(10) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!alive(&pid1), "the closed stream's child outlived it");
        assert!(alive(&pid2), "closing one stream ended another");
        assert_eq!(mine(&h), 2);

        // The operator channel still answers.
        got.clear();
        c.send(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"again\"}\n")
            .await
            .unwrap();
        collect(&mut c, &mut got, |g| {
            g.get(&0).is_some_and(|b| lines(b) >= 1)
        })
        .await;
        assert!(String::from_utf8_lossy(&got[&0]).contains("\"again\""));

        // A stream the lite transport does not serve: refused alone.
        c.open(3, StreamKind::Pair).await.unwrap();
        let refused = tokio::time::timeout(Duration::from_secs(10), c.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(&refused, Received::StreamClose(3, code, _) if *code == CLOSE_REFUSED),
            "{refused:?}"
        );
        // A reused id is a protocol error: the whole connection closes.
        // (Checked last, as it ends the connection.)
        assert!(alive(&pid2));
        assert_eq!(mine(&h), 2);
        c.open(2, StreamKind::Pane).await.unwrap();
        let end = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match c.recv().await.unwrap() {
                    Received::Data(_) | Received::StreamData(..) | Received::Opened(_) => continue,
                    other => return other,
                }
            }
        })
        .await
        .unwrap();
        assert!(
            matches!(&end, Received::Close(code, r) if *code == CLOSE_REFUSED && r.contains("reused")),
            "{end:?}"
        );
        let t0 = Instant::now();
        while (alive(&pid2) || mine(&h) > 0) && t0.elapsed() < Duration::from_secs(10) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!alive(&pid2), "the connection's streams end with it");
        assert_eq!(mine(&h), 0);
    }
    h.d.shutdown().await;
}

/// Older peers keep the old behaviour: a device that does not offer
/// multiplexing gets one stream per connection, the pair stream never
/// multiplexes, and a device offering it to a host that does not grant
/// it falls back to one stream per connection.
#[tokio::test]
async fn mux_falls_back_for_old_peers() {
    let h = host().await;
    let seed = pair(&h, Mode::Control, false).await;
    // An old device: no flag, no stream records, the old close.
    let mut c = LiteClient::dial(h.addr, false, &seed, &h.id(), StreamKind::Operator)
        .await
        .unwrap();
    assert!(!c.mux());
    assert!(c.open(1, StreamKind::Pane).await.is_err());
    c.send(PING).await.unwrap();
    let mut pending = Vec::new();
    assert_eq!(
        c.read_line(&mut pending).await.unwrap(),
        "mcp --operator --mode control"
    );
    c.close().await;
    // Pair streams are never multiplexed.
    let p = LiteClient::dial_mux(h.addr, false, &random_bytes(), &h.id(), StreamKind::Pair)
        .await
        .unwrap();
    assert!(!p.mux());
    p.close().await;
    h.d.shutdown().await;

    // An old host: it reads the flag but grants nothing.
    let host_seed = random_bytes();
    let host_id = jonggrang_sdk_core::lite::ed25519_public(&host_seed);
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let old = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let (r, w) = s.into_split();
        let (mut reader, mut writer) = open_io(r, w).await.unwrap();
        let msg = reader.next().await.unwrap().unwrap();
        let mut resp = Responder::new(&host_seed, random_bytes());
        let hello = resp.read_hello(&msg).unwrap();
        assert_eq!(hello.flags, FLAG_MUX, "the device offers multiplexing");
        let (out, t) = resp.reply(&Reply::accept(HOST_MAX_RECORD)).unwrap();
        let mut framed = Vec::new();
        frame_message(&out, &mut framed).unwrap();
        writer.send(&framed).await.unwrap();
        assert!(!t.unwrap().mux());
    });
    let c = LiteClient::dial_mux(addr, false, &random_bytes(), &host_id, StreamKind::Operator)
        .await
        .unwrap();
    assert!(!c.mux(), "an old host grants no multiplexing");
    old.await.unwrap();
}

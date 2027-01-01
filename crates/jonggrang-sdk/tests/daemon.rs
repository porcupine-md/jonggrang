//! The SDK against the real host daemon (jg-tunnel), in-process, relays off.
//! Operator streams run a small stand-in operator server (python3) instead
//! of `jonggrang mcp --operator`; term streams run a shell.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use jg_tunnel::daemon::{Answer, Daemon, DaemonConfig};
use jg_tunnel::mode::Mode as HostMode;
use jg_tunnel::store::{Devices, TunnelDir};
use jg_tunnel::Relay;
use jonggrang_sdk::{
    Client, DeviceKey, Error, EventFilter, FileStore, LiteAddr, Machine, Mode, NewTask, PairCancel,
    PairProgress, PaneEvent, PaneOptions, Relays, Session, TermEvent, TermOptions, Ticket,
};

/// A stand-in operator server: MCP over stdio. Tools echo their name,
/// arguments and the device; read-only mode refuses write tools as the real
/// one does; `events_wait` returns one event per call.
const FAKE_OPERATOR: &str = r#"#!/usr/bin/env python3
import json, os, sys
mode = sys.argv[sys.argv.index("--mode") + 1]
device = os.environ.get("JG_TUNNEL_DEVICE", "")
if "--pane-stream" in sys.argv:
    # The pane stream: frames on stdout, as `--pane-stream` serves them.
    import struct
    pane = sys.argv[sys.argv.index("--pane-stream") + 1]
    sb = sys.argv[sys.argv.index("--pane-scrollback") + 1] if "--pane-scrollback" in sys.argv else ""
    def frame(tag, p):
        sys.stdout.buffer.write(struct.pack(">BI", tag, len(p)) + p)
        sys.stdout.buffer.flush()
    if pane != "w1:p2":
        frame(4, ("no pane %s in this operator's scope (see pane_list)" % pane).encode())
        sys.exit(0)
    snap = {"cols": 80, "rows": 24, "alternate_screen": False,
            "cursor": {"x": 2, "y": 0, "visible": True, "shape": 0},
            "scrollback": "sb=" + sb, "screen": "mode=" + mode, "title": pane}
    frame(6, json.dumps(snap).encode())
    frame(1, b"\x1b[1mhi")
    frame(5, struct.pack(">HH", 100, 30))
    frame(3, struct.pack(">i", 0))
    sys.exit(0)
READ = {"projects_list", "team_status", "task_list", "task_get", "events_wait",
        "workspace_list", "tab_list", "pane_list", "pane_read", "diff", "files_read"}
n = 0
def out(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()
for line in sys.stdin:
    if not line.strip():
        continue
    m = json.loads(line)
    if "id" not in m:
        continue
    meth, p = m.get("method"), m.get("params") or {}
    if meth == "initialize":
        r = {"protocolVersion": p["protocolVersion"], "capabilities": {"tools": {}},
             "serverInfo": {"name": "fake-operator", "version": "0"},
             "instructions": "client=" + p["clientInfo"]["name"]}
    elif meth == "ping":
        r = {}
    elif meth == "tools/list":
        r = {"tools": [{"name": t} for t in sorted(READ)]}
    elif meth == "tools/call":
        name, args = p["name"], p.get("arguments") or {}
        if mode == "read-only" and name not in READ:
            r = {"content": [{"type": "text", "text": name + " refused: this operator server runs in read-only mode"}], "isError": True}
        elif name == "events_wait":
            n += 1
            ev = {"kind": "task.done", "n": n, "project": args.get("project")}
            r = {"content": [{"type": "text", "text": json.dumps({"cursor": "c%d" % n, "events": [ev]})}], "isError": False}
        elif name == "task_get" and args.get("id") == "missing":
            r = {"content": [{"type": "text", "text": "no task missing"}], "isError": True}
        elif name == "pane_read":
            r = {"content": [{"type": "text", "text": "plain text, not json"}], "isError": False}
        else:
            doc = {"tool": name, "arguments": args, "mode": mode, "device": device}
            r = {"content": [{"type": "text", "text": json.dumps(doc)}], "isError": False}
    else:
        out({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no method " + meth}})
        continue
    out({"jsonrpc": "2.0", "id": m["id"], "result": r})
"#;

struct Host {
    _t: tempfile::TempDir,
    d: Daemon,
    dir: TunnelDir,
}

fn fake_operator(dir: &Path) -> PathBuf {
    let p = dir.join("fake-jonggrang");
    jg_core::testexec::write_executable(&p, FAKE_OPERATOR);
    p
}

async fn host() -> Host {
    host_with(false).await
}

/// A host; `lite`: also serving the lite transport on 127.0.0.1.
async fn host_with(lite: bool) -> Host {
    let t = tempfile::tempdir().unwrap();
    let dir = TunnelDir::new(t.path().join("tunnel"));
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.approve_timeout = Duration::from_secs(10);
    if lite {
        cfg.lite = vec!["127.0.0.1:0".parse().unwrap()];
    }
    cfg.exe = fake_operator(t.path());
    cfg.term_cmd = Some(vec![
        "sh".into(),
        "-c".into(),
        "stty size; read x; stty size; echo \"in:$x\"; exit 7".into(),
    ]);
    let d = Daemon::start(cfg).await.unwrap();
    Host { _t: t, d, dir }
}

fn ticket(h: &Host) -> Ticket {
    h.d.ticket().encode().parse().unwrap()
}

fn client(key: DeviceKey) -> Client {
    Client::new(key)
        .with_relays(Relays::Disabled)
        .with_bind_addr("127.0.0.1:0".parse().unwrap())
        .with_client_name("sdk-test")
}

/// Pairs a new device as `mode`, approving at the host.
async fn paired(h: &Host, mode: HostMode) -> (Client, Machine) {
    let mut offer = h.d.offer_pair(mode, Some(3600), Duration::from_secs(60));
    // The code works without its dash and in lower case.
    let code = offer.code.replace('-', "").to_ascii_lowercase();
    let approver = tokio::spawn(async move {
        let a = offer.requests.recv().await.unwrap();
        let name = a.name.clone();
        a.answer(Answer::Approve);
        name
    });
    let c = client(DeviceKey::generate());
    let m = c.pair(&ticket(h), &code, "sdk device").await.unwrap();
    assert_eq!(approver.await.unwrap(), "sdk device");
    (c, m)
}

fn timeout<F: std::future::Future>(f: F) -> tokio::time::Timeout<F> {
    tokio::time::timeout(Duration::from_secs(15), f)
}

#[tokio::test]
async fn pair_save_connect_and_call_operator_tools() {
    let h = host().await;
    let (c, m) = paired(&h, HostMode::Control).await;
    assert_eq!(m.mode, Mode::Control);
    assert_eq!(m.id, h.d.id().to_string());
    assert!(m.expires.is_some());
    let devices = Devices::load(&h.dir.devices()).unwrap();
    assert_eq!(devices.get(&c.device_id()).unwrap().name, "sdk device");

    // The store round-trips the key and the machine, in jonggrang's format.
    let t = tempfile::tempdir().unwrap();
    let store = FileStore::new(t.path().join("id"));
    store.save_machine(&m).unwrap();
    let saved = jg_tunnel::store::Machines::load(&t.path().join("id/machines.json")).unwrap();
    assert_eq!(saved.machines[0].id, m.id);
    let m2 = store.machine(&m.id[..8]).unwrap();
    assert_eq!(m2, m);

    let session = c.connect(&m2).await.unwrap();
    let op = timeout(session.operator()).await.unwrap().unwrap();
    assert_eq!(op.server_info()["instructions"], "client=sdk-test");
    op.ping().await.unwrap();
    assert!(!op.tools().await.unwrap().is_empty());

    let status = op.team_status().await.unwrap();
    assert_eq!(status["tool"], "team_status");
    assert_eq!(status["mode"], "control");
    assert!(
        status["device"]
            .as_str()
            .unwrap()
            .starts_with("sdk device ("),
        "{status}"
    );

    // Typed methods send the tool's argument names; with_project scopes them.
    let p = op.with_project("demo");
    let mut task = NewTask::new("Add a menu");
    task.id = Some("menu".into());
    task.paths = vec!["src/menu/**".into()];
    let added = p.task_add(&task).await.unwrap();
    assert_eq!(added["tool"], "task_add");
    assert_eq!(
        added["arguments"],
        serde_json::json!({"id": "menu", "title": "Add a menu", "paths": ["src/menu/**"], "project": "demo"})
    );
    let r = p.reviews().await.unwrap();
    assert_eq!(r["arguments"]["status"], "approval");
    let r = p.review_reject("menu", "tests fail").await.unwrap();
    assert_eq!(
        r["arguments"],
        serde_json::json!({"task": "menu", "reason": "tests fail", "project": "demo"})
    );
    let r = op.pane_keys("p1", &["ctrl+c"]).await.unwrap();
    assert_eq!(
        r["arguments"],
        serde_json::json!({"pane": "p1", "keys": ["ctrl+c"]})
    );
    // Text that is not JSON comes back as a JSON string.
    assert_eq!(
        op.pane_read("p1", Some(10), false).await.unwrap(),
        "plain text, not json"
    );
    // The raw escape hatch.
    let r = op
        .call("notify", serde_json::json!({"title": "hi"}))
        .await
        .unwrap();
    assert_eq!(r["arguments"]["title"], "hi");
    // A refusing tool is a typed error; so is a JSON-RPC error.
    match op.task("missing").await {
        Err(Error::Tool { tool, message, .. }) => {
            assert_eq!(
                (tool.as_str(), message.as_str()),
                ("task_get", "no task missing")
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        op.request("nope", serde_json::json!({})).await,
        Err(Error::Rpc { code: -32601, .. })
    ));

    // Calls run concurrently on one stream.
    let (a, b) = tokio::join!(op.projects(), op.workspaces());
    assert_eq!(
        (a.unwrap()["tool"].clone(), b.unwrap()["tool"].clone()),
        ("projects_list".into(), "workspace_list".into())
    );

    // Events as an async stream.
    let mut events = p.events(EventFilter {
        kinds: vec!["task".into()],
        ..EventFilter::default()
    });
    for n in 1..=3 {
        let e = timeout(events.next()).await.unwrap().unwrap().unwrap();
        assert_eq!(e["n"], n);
        assert_eq!(e["project"], "demo");
    }
    drop(events);
    op.close().await;
    session.close().await;
    h.d.shutdown().await;
}

#[tokio::test]
async fn read_only_devices_get_mode_too_low() {
    let h = host().await;
    let (c, m) = paired(&h, HostMode::ReadOnly).await;
    assert_eq!(m.mode, Mode::ReadOnly);
    let session = c.connect(&m).await.unwrap();
    let op = timeout(session.operator()).await.unwrap().unwrap();
    assert!(op.team_status().await.is_ok());
    let err = op.task_cancel("t1", "no").await.unwrap_err();
    assert!(matches!(err, Error::ModeTooLow(_)), "{err:?}");
    // No terminal for read-only devices: the host closes the connection.
    let err = match timeout(session.terminal(80, 24)).await.unwrap() {
        Err(e) => e,
        Ok(mut t) => timeout(t.read()).await.unwrap().unwrap_err(),
    };
    assert!(matches!(err, Error::ModeTooLow(_)), "{err:?}");
    session.close().await;
    h.d.shutdown().await;
}

#[tokio::test]
async fn unpaired_revoked_and_refused_pairing() {
    let h = host().await;
    // A device the host never paired.
    let stranger = client(DeviceKey::generate());
    let session = stranger.connect_ticket(&ticket(&h)).await.unwrap();
    let err = timeout(session.operator()).await.unwrap().unwrap_err();
    assert!(matches!(err, Error::NotPaired(_)), "{err:?}");
    session.close().await;

    // A wrong code.
    let _offer =
        h.d.offer_pair(HostMode::Full, None, Duration::from_secs(60));
    let err = stranger
        .pair(&ticket(&h), "AAAA-AAAA", "x")
        .await
        .unwrap_err();
    assert!(matches!(err, Error::PairRefused(_)), "{err:?}");

    // Revoked while connected: the next call says so.
    let (c, m) = paired(&h, HostMode::Full).await;
    let session = c.connect(&m).await.unwrap();
    let op = timeout(session.operator()).await.unwrap().unwrap();
    op.ping().await.unwrap();
    let mut ds = Devices::load(&h.dir.devices()).unwrap();
    ds.remove(&c.device_id()).unwrap();
    ds.save(&h.dir.devices()).unwrap();
    h.d.reload().unwrap();
    let err = timeout(op.ping()).await.unwrap().unwrap_err();
    assert!(matches!(err, Error::Revoked(_)), "{err:?}");
    session.close().await;
    h.d.shutdown().await;
}

#[tokio::test]
async fn terminal_input_output_resize_and_exit() {
    let h = host().await;
    let (c, m) = paired(&h, HostMode::Control).await;
    let session = c.connect(&m).await.unwrap();
    check_terminal(&session).await;
    session.close().await;
    h.d.shutdown().await;
}

/// A control device's terminal: size, output, resize, input, exit status.
async fn check_terminal(session: &Session) {
    let mut term = timeout(session.terminal_with(TermOptions::new(90, 33)))
        .await
        .unwrap()
        .unwrap();
    // The pty has the asked size; then resize it before the second `stty`.
    let mut text = Vec::new();
    while !String::from_utf8_lossy(&text).contains("33 90") {
        match timeout(term.read()).await.unwrap().unwrap() {
            Some(TermEvent::Output(d)) => text.extend_from_slice(&d),
            other => panic!("{other:?}: {}", String::from_utf8_lossy(&text)),
        }
    }
    term.resize(100, 40).await.unwrap();
    term.write(b"abc\n").await.unwrap();
    let mut code = None;
    while let Some(ev) = timeout(term.read()).await.unwrap().unwrap() {
        match ev {
            TermEvent::Output(d) => text.extend_from_slice(&d),
            TermEvent::Exit(c) => code = Some(c),
            other => panic!("{other:?}"),
        }
    }
    let text = String::from_utf8_lossy(&text);
    assert_eq!(code, Some(7), "{text}");
    assert!(text.contains("33 90"), "{text}");
    assert!(text.contains("40 100"), "{text}");
    assert!(text.contains("in:abc"), "{text}");
    assert!(term.read().await.unwrap().is_none());
    term.detach().await;
}

/// Session::pane_stream: snapshot, raw output, resize and exit, in every
/// mode (viewing only); a pane outside the scope is refused.
#[tokio::test]
async fn pane_stream_snapshot_output_resize_and_exit() {
    let h = host().await;
    for mode in [HostMode::ReadOnly, HostMode::Control] {
        let (c, m) = paired(&h, mode).await;
        let session = c.connect(&m).await.unwrap();
        check_pane_stream(&session, mode).await;
        session.close().await;
    }
    h.d.shutdown().await;
}

/// A pane stream in `mode`: snapshot, output, resize, exit; a pane outside
/// the scope and a bad id are refused.
async fn check_pane_stream(session: &Session, mode: HostMode) {
    {
        let mut ps =
            timeout(session.pane_stream_with(PaneOptions::new("w1:p2").scrollback_lines(5)))
                .await
                .unwrap()
                .unwrap();
        let mut events = Vec::new();
        while let Some(ev) = timeout(ps.next()).await.unwrap() {
            events.push(ev.unwrap());
        }
        let PaneEvent::Snapshot(snap) = &events[0] else {
            panic!("{events:?}");
        };
        assert_eq!((snap.cols, snap.rows), (80, 24));
        assert_eq!(snap.screen, format!("mode={mode}"));
        assert_eq!(snap.scrollback, "sb=5");
        assert_eq!(snap.cursor.unwrap().x, 2);
        assert_eq!(snap.title.as_deref(), Some("w1:p2"));
        assert_eq!(
            events[1..],
            [
                PaneEvent::Data(b"\x1b[1mhi".to_vec()),
                PaneEvent::Resize {
                    cols: 100,
                    rows: 30
                },
                PaneEvent::Exit,
            ]
        );

        let mut ps = timeout(session.pane_stream("w2:p1"))
            .await
            .unwrap()
            .unwrap();
        match timeout(ps.next()).await.unwrap() {
            Some(Err(Error::Refused(why))) => assert!(why.contains("no pane w2:p1"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert!(ps.next().await.is_none());
        assert!(matches!(
            session.pane_stream("bad id").await,
            Err(Error::Invalid(_))
        ));
    }
}

/// The host's lite address: raw TCP, or WebSocket.
fn lite_addr(h: &Host, ws: bool) -> LiteAddr {
    let a = h.d.lite_addrs()[0].to_string();
    if ws {
        LiteAddr::websocket(a)
    } else {
        LiteAddr::tcp(a)
    }
}

/// Pairs a new device over lite as `mode`, approving at the host.
async fn paired_lite(h: &Host, mode: HostMode, ws: bool) -> (Client, Machine) {
    let mut offer = h.d.offer_pair(mode, Some(3600), Duration::from_secs(60));
    let code = offer.code.clone();
    let approver = tokio::spawn(async move {
        let a = offer.requests.recv().await.unwrap();
        a.answer(Answer::Approve);
    });
    let c = client(DeviceKey::generate());
    let m = timeout(c.pair_lite(
        &lite_addr(h, ws),
        &h.d.id().to_string(),
        &code,
        "lite device",
    ))
    .await
    .unwrap()
    .unwrap();
    approver.await.unwrap();
    (c, m)
}

#[tokio::test]
async fn lite_pair_save_connect_and_call() {
    let h = host_with(true).await;
    for ws in [false, true] {
        let (c, m) = paired_lite(&h, HostMode::Control, ws).await;
        assert_eq!((m.transport.as_str(), m.mode), ("lite", Mode::Control));
        assert_eq!(m.id, h.d.id().to_string());
        assert_eq!(m.lite_addr().unwrap(), lite_addr(&h, ws));
        assert!(m.ticket().is_err());

        // Saved and loaded like any machine; connect picks lite.
        let t = tempfile::tempdir().unwrap();
        let store = FileStore::new(t.path().join("id"));
        store.save_machine(&m).unwrap();
        let m2 = store.machine(&m.name).unwrap();
        assert_eq!(m2, m);
        let session = c.connect(&m2).await.unwrap();
        assert_eq!(session.transport(), "lite");
        let op = timeout(session.operator()).await.unwrap().unwrap();
        assert_eq!(op.server_info()["instructions"], "client=sdk-test");
        let status = op.team_status().await.unwrap();
        assert_eq!(status["mode"], "control");
        assert!(
            status["device"]
                .as_str()
                .unwrap()
                .starts_with("lite device ("),
            "{status}"
        );
        // Large answers and concurrent calls cross many records.
        let big = "x".repeat(200_000);
        let (a, b) = tokio::join!(
            op.call("notify", serde_json::json!({"title": big})),
            op.projects()
        );
        assert_eq!(
            a.unwrap()["arguments"]["title"].as_str().unwrap().len(),
            200_000
        );
        assert_eq!(b.unwrap()["tool"], "projects_list");
        op.close().await;
    }
    h.d.shutdown().await;
}

/// The term and pane streams over lite (TCP and WebSocket): the same
/// Session::terminal and Session::pane_stream as over iroh; read-only
/// devices may watch panes but get no terminal.
#[tokio::test]
async fn lite_terminal_and_pane_stream() {
    let h = host_with(true).await;
    for ws in [false, true] {
        let (c, m) = paired_lite(&h, HostMode::Control, ws).await;
        let session = c.connect(&m).await.unwrap();
        assert_eq!(session.transport(), "lite");
        check_terminal(&session).await;
        check_pane_stream(&session, HostMode::Control).await;
        session.close().await;

        let (c, m) = paired_lite(&h, HostMode::ReadOnly, ws).await;
        let session = c.connect(&m).await.unwrap();
        let err = timeout(session.terminal(80, 24))
            .await
            .unwrap()
            .unwrap_err();
        assert!(matches!(err, Error::ModeTooLow(_)), "{err:?}");
        check_pane_stream(&session, HostMode::ReadOnly).await;
        session.close().await;
    }
    h.d.shutdown().await;
}

#[tokio::test]
async fn lite_read_only_unpaired_and_revoked() {
    let h = host_with(true).await;
    let host_id = h.d.id().to_string();

    // A device the host never paired: refused in the handshake.
    let stranger = client(DeviceKey::generate());
    let s = stranger
        .connect_lite(&lite_addr(&h, false), &host_id)
        .unwrap();
    let err = timeout(s.operator()).await.unwrap().unwrap_err();
    assert!(matches!(err, Error::NotPaired(_)), "{err:?}");
    // A wrong code.
    let _offer =
        h.d.offer_pair(HostMode::Full, None, Duration::from_secs(60));
    let err = timeout(stranger.pair_lite(&lite_addr(&h, false), &host_id, "AAAA-AAAA", "x"))
        .await
        .unwrap()
        .unwrap_err();
    assert!(matches!(err, Error::PairRefused(_)), "{err:?}");

    // Read-only: write tools are ModeTooLow.
    let (c, m) = paired_lite(&h, HostMode::ReadOnly, false).await;
    let op = timeout(c.connect(&m).await.unwrap().operator())
        .await
        .unwrap()
        .unwrap();
    assert!(op.team_status().await.is_ok());
    let err = op.task_cancel("t1", "no").await.unwrap_err();
    assert!(matches!(err, Error::ModeTooLow(_)), "{err:?}");

    // Revoked while connected: the host's close record says so.
    let (c, m) = paired_lite(&h, HostMode::Full, true).await;
    let op = timeout(c.connect(&m).await.unwrap().operator())
        .await
        .unwrap()
        .unwrap();
    op.ping().await.unwrap();
    let mut ds = Devices::load(&h.dir.devices()).unwrap();
    ds.remove(&c.device_id()).unwrap();
    ds.save(&h.dir.devices()).unwrap();
    h.d.reload().unwrap();
    let err = timeout(op.ping()).await.unwrap().unwrap_err();
    assert!(matches!(err, Error::Revoked(_)), "{err:?}");
    // And a new connection: not paired.
    let err = timeout(c.connect(&m).await.unwrap().operator())
        .await
        .unwrap()
        .unwrap_err();
    assert!(matches!(err, Error::NotPaired(_)), "{err:?}");
    h.d.shutdown().await;
}

#[tokio::test]
async fn pair_from_uri_over_iroh_and_lite() {
    let h = host_with(true).await;
    // iroh: the URI `tunnel pair` shows, with the ticket in it.
    let mut offer =
        h.d.offer_pair(HostMode::Control, None, Duration::from_secs(60));
    let uri = format!(
        "jonggrang://pair?v=1&ticket={}&code={}&mode=control",
        ticket(&h),
        offer.code
    );
    let approver = tokio::spawn(async move {
        offer.requests.recv().await.unwrap().answer(Answer::Approve);
    });
    let c = client(DeviceKey::generate());
    let m = timeout(c.pair_from_uri(&uri, "uri device"))
        .await
        .unwrap()
        .unwrap();
    approver.await.unwrap();
    assert_eq!(m.id, h.d.id().to_string());
    assert!(!m.is_lite());

    // lite: an unreachable address first, then the host's; the device
    // moves on to the second.
    let mut offer =
        h.d.offer_pair(HostMode::ReadOnly, None, Duration::from_secs(60));
    let uri = format!(
        "jonggrang://pair?v=1&lite=1&host={}&addr=127.0.0.1:1&addr={}&code={}",
        h.d.id(),
        h.d.lite_addrs()[0],
        offer.code
    );
    let approver = tokio::spawn(async move {
        offer.requests.recv().await.unwrap().answer(Answer::Approve);
    });
    let c = client(DeviceKey::generate());
    let m = timeout(c.pair_from_uri(&uri, "lite uri device"))
        .await
        .unwrap()
        .unwrap();
    approver.await.unwrap();
    assert!(m.is_lite());
    assert_eq!(m.mode, Mode::ReadOnly);
    h.d.shutdown().await;
}

/// Records every [`PairProgress`] a pairing reports.
#[derive(Clone, Default)]
struct Steps(std::sync::Arc<std::sync::Mutex<Vec<PairProgress>>>);

impl Steps {
    fn get(&self) -> Vec<PairProgress> {
        self.0.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn pair_with_reports_progress_and_can_be_cancelled() {
    let h = host().await;
    // Approved.
    let mut offer =
        h.d.offer_pair(HostMode::Control, None, Duration::from_secs(60));
    let code = offer.code.clone();
    let approver = tokio::spawn(async move {
        offer.requests.recv().await.unwrap().answer(Answer::Approve);
    });
    let c = client(DeviceKey::generate());
    let steps = Steps::default();
    let s = steps.clone();
    let on = move |p: PairProgress| s.0.lock().unwrap().push(p);
    timeout(c.pair_with(&ticket(&h), &code, "progress", &on, &PairCancel::new()))
        .await
        .unwrap()
        .unwrap();
    approver.await.unwrap();
    assert_eq!(
        steps.get(),
        [
            PairProgress::Connecting,
            PairProgress::WaitingForApproval,
            PairProgress::Approved
        ]
    );

    // Denied, and the approval timing out (the host's reason says so).
    for (reason, expired) in [
        ("not today", false),
        ("timed out waiting for the host's approval", true),
    ] {
        let mut offer =
            h.d.offer_pair(HostMode::Control, None, Duration::from_secs(60));
        let code = offer.code.clone();
        let approver = tokio::spawn(async move {
            let a = offer.requests.recv().await.unwrap();
            a.answer(Answer::Deny(reason.into()));
        });
        let steps = Steps::default();
        let s = steps.clone();
        let on = move |p: PairProgress| s.0.lock().unwrap().push(p);
        let err = timeout(c.pair_with(&ticket(&h), &code, "progress", &on, &PairCancel::new()))
            .await
            .unwrap()
            .unwrap_err();
        approver.await.unwrap();
        assert!(matches!(err, Error::PairRefused(_)), "{err:?}");
        let last = steps.get().pop().unwrap();
        assert!(
            matches!(
                (&last, expired),
                (PairProgress::Expired(_), true) | (PairProgress::Denied(_), false)
            ),
            "{reason}: {last:?}"
        );
    }

    // Cancelled while waiting for approval: nobody answers on the host.
    let offer =
        h.d.offer_pair(HostMode::Control, None, Duration::from_secs(60));
    let cancel = PairCancel::new();
    let k = cancel.clone();
    let on = move |p: PairProgress| {
        if p == PairProgress::WaitingForApproval {
            k.cancel();
        }
    };
    let err = timeout(c.pair_with(&ticket(&h), &offer.code, "cancelled", &on, &cancel))
        .await
        .unwrap()
        .unwrap_err();
    assert!(matches!(err, Error::Cancelled), "{err:?}");
    assert_eq!(err.code(), "cancelled");
    assert!(cancel.is_cancelled());
    // An already cancelled handle stops before dialling.
    let steps = Steps::default();
    let s = steps.clone();
    let on = move |p: PairProgress| s.0.lock().unwrap().push(p);
    let err = c
        .pair_with(&ticket(&h), "AAAA-AAAA", "x", &on, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Cancelled), "{err:?}");
    assert!(steps.get().is_empty());
    h.d.shutdown().await;
}

/// A ticket for the host's id with no address at all: with relays,
/// address lookup and mdns off, an iroh dial fails at once (unreachable).
fn dead_ticket(h: &Host) -> Ticket {
    let id: jonggrang_sdk::iroh_base::EndpointId = h.d.id().to_string().parse().unwrap();
    Ticket::new(jonggrang_sdk::iroh_base::EndpointAddr::new(id))
}

#[tokio::test]
async fn an_iroh_machine_falls_back_to_its_lite_addresses() {
    let h = host_with(true).await;
    let (c, mut m) = paired(&h, HostMode::Control).await;
    let c = c.with_mdns(false);
    m.ticket = dead_ticket(&h).encode();
    // Without lite addresses the dial is unreachable.
    let session = c.connect(&m).await.unwrap();
    let err = timeout(session.operator()).await.unwrap().unwrap_err();
    assert!(matches!(err, Error::Unreachable(_)), "{err:?}");
    session.close().await;
    // With them (an unreachable one first), lite answers, and the session
    // stays on lite.
    m.lite = vec!["127.0.0.1:1".into(), lite_addr(&h, true).to_string()];
    let store = FileStore::new(h._t.path().join("client"));
    store.save_machine(&m).unwrap();
    let m = store.machine(&m.name).unwrap();
    assert_eq!(m.lite.len(), 2);
    let session = c.connect(&m).await.unwrap();
    assert_eq!(session.transport(), "iroh");
    let op = timeout(session.operator()).await.unwrap().unwrap();
    op.ping().await.unwrap();
    assert_eq!(session.transport(), "lite");
    assert!(session.lite_addr().is_some());
    let op2 = timeout(session.operator()).await.unwrap().unwrap();
    op2.ping().await.unwrap();
    session.close().await;
    h.d.shutdown().await;
}

#[tokio::test]
async fn an_iroh_pairing_uri_keeps_its_lite_addresses() {
    let h = host_with(true).await;
    let mut offer =
        h.d.offer_pair(HostMode::Control, None, Duration::from_secs(60));
    // iroh is unreachable (no address): the URI's lite address pairs.
    let uri = format!(
        "jonggrang://pair?v=1&ticket={}&addr={}&code={}",
        dead_ticket(&h),
        h.d.lite_addrs()[0],
        offer.code
    );
    let approver = tokio::spawn(async move {
        offer.requests.recv().await.unwrap().answer(Answer::Approve);
    });
    let c = client(DeviceKey::generate()).with_mdns(false);
    let steps = Steps::default();
    let s = steps.clone();
    let on = move |p: PairProgress| s.0.lock().unwrap().push(p);
    let m = timeout(c.pair_from_uri_with(&uri, "uri device", &on, &PairCancel::new()))
        .await
        .unwrap()
        .unwrap();
    approver.await.unwrap();
    // Saved as the iroh host it is, with its lite address kept.
    assert!(!m.is_lite());
    assert_eq!(m.id, h.d.id().to_string());
    assert_eq!(m.ticket, dead_ticket(&h).encode());
    assert_eq!(m.lite, [h.d.lite_addrs()[0].to_string()]);
    assert_eq!(steps.get().last(), Some(&PairProgress::Approved));
    // And it connects (over lite).
    let session = c.connect(&m).await.unwrap();
    timeout(session.operator())
        .await
        .unwrap()
        .unwrap()
        .ping()
        .await
        .unwrap();
    session.close().await;
    h.d.shutdown().await;
}

/// Over lite the streams of a session share one multiplexed connection:
/// detaching the terminal or finishing a pane stream closes that stream
/// alone, and the operator channel keeps answering.
#[tokio::test]
async fn lite_streams_share_one_connection_and_close_alone() {
    let h = host_with(true).await;
    let (c, m) = paired_lite(&h, HostMode::Control, false).await;
    let session = c.connect(&m).await.unwrap();
    let op = timeout(session.operator()).await.unwrap().unwrap();
    op.ping().await.unwrap();
    let mut term = timeout(session.terminal(90, 33)).await.unwrap().unwrap();
    let mut text = Vec::new();
    while !String::from_utf8_lossy(&text).contains("33 90") {
        match timeout(term.read()).await.unwrap().unwrap() {
            Some(TermEvent::Output(d)) => text.extend_from_slice(&d),
            other => panic!("{other:?}"),
        }
    }
    let mine = || {
        h.d.status()
            .connections
            .iter()
            .filter(|x| x.device == c.device_id())
            .map(|x| x.kind.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(mine().len(), 2);
    term.detach().await;
    let t0 = std::time::Instant::now();
    while mine().len() > 1 && t0.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(mine(), ["operator"], "detach closed the terminal alone");
    op.ping().await.unwrap();
    check_pane_stream(&session, HostMode::Control).await;
    op.ping().await.unwrap();
    // One connection: the terminal and the pane streams were streams 1..
    // of the operator's connection.
    let log = jg_tunnel::store::read_log(&h.dir.log(), None).unwrap();
    let connects: Vec<String> = log
        .iter()
        .filter(|e| e.event == "connect" && e.device.as_deref() == Some(&c.device_id()))
        .filter_map(|e| e.reason.clone())
        .collect();
    assert!(connects.len() >= 3, "{connects:?}");
    assert!(connects[0].ends_with("(stream 0)"), "{connects:?}");
    assert!(connects[1].ends_with("(stream 1)"), "{connects:?}");
    session.close().await;
    h.d.shutdown().await;
}

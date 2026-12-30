//! Client protocol 1 (docs/protocol.md) end to end on one machine: the
//! tunnel daemon in this process (relays off, 127.0.0.1) runs the built
//! `jonggrang` for the operator stream (`mcp --operator`) and the term
//! stream (`attach` in a pty), in sandbox dirs and a private candi session
//! (never the user's).

use std::path::PathBuf;
use std::time::Duration;

use jg_tunnel::daemon::{Daemon, DaemonConfig};
use jg_tunnel::mode::Mode;
use jg_tunnel::store::TunnelDir;
use jg_tunnel::tokio;
use jg_tunnel::wire::{self, TermRequest};
use jg_tunnel::{client, Relay, StreamKind, Tunnel};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

use super::attach_test::{built_binary, pair, Sandbox};

/// The host's `jonggrang`, started in the sandbox dir (so `attach` never
/// picks this repository's project).
fn host_exe_in_sandbox(sb: &Sandbox) -> PathBuf {
    let inner = sb.host_exe();
    let p = sb.base.join("host-jonggrang-cd");
    let script = format!(
        "#!/bin/sh\ncd '{}' || exit 1\nexec '{}' \"$@\"\n",
        sb.base.display(),
        inner.display()
    );
    std::fs::write(&p, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

struct Host {
    d: Daemon,
    dir: TunnelDir,
    project: PathBuf,
}

fn start(rt: &tokio::runtime::Runtime, sb: &Sandbox) -> Host {
    start_scoped(rt, sb, true)
}

/// `project_scope`: `tunnel up --project <sandbox project>`, which also
/// refuses attaching a session that holds no shared project.
fn start_scoped(rt: &tokio::runtime::Runtime, sb: &Sandbox, project_scope: bool) -> Host {
    let dir = TunnelDir::new(sb.base.join("host").join("tunnel"));
    let project = sb.base.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.exe = host_exe_in_sandbox(sb);
    if project_scope {
        cfg.operator_projects = vec![std::fs::canonicalize(&project).unwrap()];
    }
    let d = rt.block_on(Daemon::start(cfg)).unwrap();
    Host { d, dir, project }
}

/// A client endpoint with the sandbox client's device key.
async fn device(sb: &Sandbox) -> Tunnel {
    let key = jg_tunnel::load_or_create_secret_key(&sb.client_dir().device_key()).unwrap();
    Tunnel::bind(
        key,
        jg_tunnel::Config {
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

/// One operator stream: send each request, read one reply per request.
async fn operator(t: &Tunnel, h: &Host, reqs: &[Value]) -> Vec<Value> {
    let conn = client::dial_kind(t, &h.d.ticket(), StreamKind::Operator)
        .await
        .unwrap();
    let mut s = Tunnel::open_on(conn.clone(), StreamKind::Operator)
        .await
        .unwrap();
    let mut r = BufReader::new(s.recv);
    let mut out = Vec::new();
    for q in reqs {
        s.send.write_all(format!("{q}\n").as_bytes()).await.unwrap();
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(30), r.read_line(&mut line))
            .await
            .expect("operator reply timed out")
            .unwrap();
        out.push(serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}")));
    }
    s.send.finish().unwrap();
    conn.close(jg_tunnel::daemon::CLOSE_DONE.into(), b"done");
    out
}

fn tool_names(reply: &Value) -> Vec<String> {
    reply["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn tunnel_operator_stream_round_trip_per_mode() {
    let Some(bin) = built_binary() else {
        eprintln!("skipped: build jonggrang first (cargo build -p jg-cli)");
        return;
    };
    let sb = Sandbox::new(bin);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let h = start(&rt, &sb);
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "sdk-test"}}});
    let list = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
    let read = json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "projects_list", "arguments": {}}});
    let write = json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": {"name": "team_down", "arguments": {"project": h.project.display().to_string()}}});

    pair(&h.dir, &sb.client_dir(), &h.d, Mode::ReadOnly);
    let t = rt.block_on(device(&sb));
    let r = rt.block_on(operator(&t, &h, &[init.clone(), list.clone(), read, write]));
    assert_eq!(r[0]["result"]["serverInfo"]["name"], "jonggrang-operator");
    let instructions = r[0]["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("Mode: read-only"), "{instructions}");
    let names = tool_names(&r[1]);
    assert!(names.contains(&"projects_list".to_string()), "{names:?}");
    assert!(!names.contains(&"team_down".to_string()), "{names:?}");
    assert_eq!(r[2]["result"]["isError"], false, "{}", r[2]);
    let refused = &r[3]["result"];
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("read-only mode"),
        "{refused}"
    );

    // The same device moved to control (a reconnect): the write tools exist.
    pair(&h.dir, &sb.client_dir(), &h.d, Mode::Control);
    let r = rt.block_on(operator(&t, &h, &[init, list]));
    assert!(r[0]["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("Mode: control"));
    assert!(tool_names(&r[1]).contains(&"team_down".to_string()));

    // The tunnel log names the device for each operator stream.
    let log = jg_tunnel::store::read_log(&h.dir.log(), None).unwrap();
    let ops: Vec<_> = log.iter().filter(|e| e.event == "operator").collect();
    assert_eq!(ops.len(), 2);
    assert_eq!(ops[0].name.as_deref(), Some("laptop"));
    rt.block_on(h.d.shutdown());
}

#[test]
fn tunnel_term_stream_attaches_a_sandbox_session_in_a_pty() {
    let Some(bin) = built_binary() else {
        eprintln!("skipped: build jonggrang first (cargo build -p jg-cli)");
        return;
    };
    let sb = Sandbox::new(bin);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let h = start_scoped(&rt, &sb, false);

    // Read-only devices get no terminal.
    pair(&h.dir, &sb.client_dir(), &h.d, Mode::ReadOnly);
    let t = rt.block_on(device(&sb));
    let reason = rt.block_on(async {
        let conn = client::dial_kind(&t, &h.d.ticket(), StreamKind::Term)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), conn.closed())
            .await
            .unwrap()
    });
    assert!(
        client::describe_close(&reason).contains("needs mode control"),
        "{reason}"
    );

    pair(&h.dir, &sb.client_dir(), &h.d, Mode::Control);
    assert!(!sb.session_running());
    let session = sb.session.clone();
    let (conn, mut s) = rt.block_on(async {
        let conn = client::dial_kind(&t, &h.d.ticket(), StreamKind::Term)
            .await
            .unwrap();
        let mut s = Tunnel::open_on(conn.clone(), StreamKind::Term)
            .await
            .unwrap();
        wire::write_json(
            &mut s.send,
            &TermRequest {
                cols: 120,
                rows: 40,
                session: Some(session),
                term: None,
            },
        )
        .await
        .unwrap();
        (conn, s)
    });
    // candi's UI comes down as terminal bytes; the session's server starts.
    let mut screen = Vec::new();
    let start = std::time::Instant::now();
    while screen.len() < 64 || !sb.session_running() {
        let f = rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(500), wire::read_frame(&mut s.recv)).await
        });
        match f {
            Ok(Ok(Some((wire::TAG_DATA, d)))) => screen.extend_from_slice(&d),
            Err(_) => {}
            other => panic!(
                "attach ended early ({other:?}): {}",
                String::from_utf8_lossy(&screen)
            ),
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "no sandbox session over the term stream: {}",
            String::from_utf8_lossy(&screen)
        );
    }
    // Resize, then detach by finishing the stream: the client exits (the
    // exit frame comes), the session's server stays.
    let code = rt.block_on(async {
        wire::write_frame(
            &mut s.send,
            wire::TAG_RESIZE,
            &wire::resize_payload(100, 30),
        )
        .await
        .unwrap();
        s.send.finish().unwrap();
        loop {
            match tokio::time::timeout(Duration::from_secs(20), wire::read_frame(&mut s.recv))
                .await
                .expect("no exit frame after detach")
            {
                Ok(Some((wire::TAG_DATA, _))) => continue,
                Ok(Some((wire::TAG_EXIT, d))) => {
                    break Some(i32::from_be_bytes([d[0], d[1], d[2], d[3]]))
                }
                Ok(Some((tag, d))) => panic!("frame {tag}: {}", String::from_utf8_lossy(&d)),
                Ok(None) | Err(_) => break None,
            }
        }
    });
    assert!(code.is_some(), "the host sends the exit status");
    assert!(sb.session_running(), "the server outlives a detach");
    conn.close(jg_tunnel::daemon::CLOSE_DONE.into(), b"done");
    rt.block_on(h.d.shutdown());
}

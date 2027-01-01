//! The firmware's code path on the PC: the same `esp32_iroh` functions and
//! the same jonggrang-sdk features (iroh, tls-rustcrypto, the getaddrinfo
//! resolver) against the real host daemon that `jonggrang tunnel up` runs,
//! in-process in a temp dir (never the user's tunnel keys or session), relays
//! off. The operator server is a small stand-in (python3), as in
//! crates/jonggrang-sdk/tests/daemon.rs.
//!
//! ```text
//! cargo +stable test --target x86_64-unknown-linux-gnu
//! ```
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use esp32_iroh::{Config, DirStore, Output, Store};
use jg_tunnel::daemon::{Answer, Daemon, DaemonConfig};
use jg_tunnel::mode::Mode as HostMode;
use jg_tunnel::store::{Devices, TunnelDir};
use jg_tunnel::Relay;
use jonggrang_sdk::{Client, Mode};

/// MCP over stdio: `team_status` echoes the device; `events_wait` returns
/// one event per call.
const FAKE_OPERATOR: &str = r#"#!/usr/bin/env python3
import json, os, sys
mode = sys.argv[sys.argv.index("--mode") + 1]
device = os.environ.get("JG_TUNNEL_DEVICE", "")
n = 0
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
    elif meth == "tools/call":
        name, args = p["name"], p.get("arguments") or {}
        if name == "events_wait":
            n += 1
            ev = {"kind": "task.done", "n": n, "kinds": args.get("kinds", [])}
            text = json.dumps({"cursor": "c%d" % n, "events": [ev]})
        else:
            text = json.dumps({"tool": name, "mode": mode, "device": device})
        r = {"content": [{"type": "text", "text": text}], "isError": False}
    else:
        r = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}) + "\n")
    sys.stdout.flush()
"#;

fn fake_operator(dir: &Path) -> PathBuf {
    let p = dir.join("fake-jonggrang");
    write_executable(&p, FAKE_OPERATOR);
    p
}

/// Writes an executable from a `sh` child, never from this process: a
/// sibling test thread's fork could inherit a write fd held here, and
/// exec'ing the file then fails with ETXTBSY. A local copy of
/// `jg_core::testexec::write_executable` (this crate is its own workspace).
fn write_executable(dst: &Path, body: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut tmp = dst.as_os_str().to_owned();
    tmp.push(".installing");
    let mut child = Command::new("sh")
        .args([
            "-c",
            r#"cat > "$1" && chmod 755 "$1" && mv -f "$1" "$2""#,
            "install",
        ])
        .arg(&tmp)
        .arg(dst)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(body.as_bytes()).unwrap();
    drop(stdin);
    assert!(child.wait().unwrap().success(), "install {}", dst.display());
}

async fn host(t: &Path) -> (Daemon, TunnelDir) {
    let dir = TunnelDir::new(t.join("tunnel"));
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.approve_timeout = Duration::from_secs(10);
    cfg.exe = fake_operator(t);
    (Daemon::start(cfg).await.unwrap(), dir)
}

/// The client exactly as the firmware builds it (main.rs).
fn firmware_client(store: &mut dyn Store) -> Client {
    let key = esp32_iroh::device_key(store).unwrap();
    Client::new(key)
        .with_dns_resolver(esp32_iroh::dns::resolver())
        .with_client_name("esp32-iroh")
}

fn timeout<F: std::future::Future>(f: F) -> tokio::time::Timeout<F> {
    tokio::time::timeout(Duration::from_secs(30), f)
}

#[tokio::test]
async fn pair_once_then_board_and_events_across_reboots() {
    let t = tempfile::tempdir().unwrap();
    let (d, dir) = host(t.path()).await;
    let mut store = DirStore(t.path().join("nvs"));

    // First boot: no key, no pairing. Pair with the ticket + code, approve
    // on the host.
    let mut offer = d.offer_pair(HostMode::ReadOnly, None, Duration::from_secs(60));
    // The device may type the code in lower case and without its dash.
    let code = offer.code.replace('-', "").to_ascii_lowercase();
    let approver = tokio::spawn(async move {
        let a = offer.requests.recv().await.unwrap();
        let name = a.name.clone();
        a.answer(Answer::Approve);
        name
    });
    let cfg = Config {
        ticket: Some(d.ticket().encode()),
        code: Some(code),
        device_name: "esp32 test".into(),
        kinds: vec!["task".into()],
        project: None,
    };
    let client = firmware_client(&mut store);
    let mut out = Vec::new();
    let m = timeout(esp32_iroh::paired(&client, &mut store, &cfg, &mut |o| {
        out.push(o)
    }))
    .await
    .unwrap()
    .unwrap();
    assert_eq!(approver.await.unwrap(), "esp32 test");
    assert_eq!(m.mode, Mode::ReadOnly);
    assert_eq!(m.id, d.id().to_string());
    assert!(matches!(&out[..], [Output::Paired(p)] if *p == m));
    let devices = Devices::load(&dir.devices()).unwrap();
    assert_eq!(devices.get(&client.device_id()).unwrap().name, "esp32 test");

    // Connect: the board, then events.
    let mut out = Vec::new();
    timeout(esp32_iroh::session(&client, &m, &cfg, Some(3), &mut |o| {
        out.push(o)
    }))
    .await
    .unwrap()
    .unwrap();
    assert_eq!(out.len(), 5, "{out:?}");
    assert_eq!(out[0], Output::Connected(m.id.clone()));
    let Output::Board(board) = &out[1] else {
        panic!("{out:?}")
    };
    assert_eq!(board["tool"], "team_status");
    assert_eq!(board["mode"], "read-only");
    assert!(
        board["device"]
            .as_str()
            .unwrap()
            .starts_with("esp32 test ("),
        "{board}"
    );
    for (i, o) in out[2..].iter().enumerate() {
        let Output::Event(e) = o else {
            panic!("{out:?}")
        };
        assert_eq!(e["n"], i + 1);
        assert_eq!(e["kinds"], serde_json::json!(["task"]));
    }

    // Reboot: same key and pairing from the store, no ticket or code needed.
    let cfg = Config {
        ticket: None,
        code: None,
        ..cfg
    };
    let client2 = firmware_client(&mut store);
    assert_eq!(client2.device_id(), client.device_id());
    let m2 = esp32_iroh::paired(&client2, &mut store, &cfg, &mut |_| panic!("paired again"))
        .await
        .unwrap();
    assert_eq!(m2, m);
    let mut out = Vec::new();
    timeout(esp32_iroh::session(
        &client2,
        &m2,
        &cfg,
        Some(1),
        &mut |o| out.push(o),
    ))
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(out.last(), Some(Output::Event(_))), "{out:?}");
}

#[tokio::test]
async fn unpaired_without_ticket_says_how_to_pair() {
    let t = tempfile::tempdir().unwrap();
    let mut store = DirStore(t.path().join("nvs"));
    let client = firmware_client(&mut store);
    let err = esp32_iroh::paired(&client, &mut store, &Config::default(), &mut |_| {})
        .await
        .unwrap_err();
    assert!(err.to_string().contains("JG_TICKET"), "{err}");
}

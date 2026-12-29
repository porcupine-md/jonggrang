//! The C SDK's POSIX example (`sdk/c`, `jg-posix`) against the real lite
//! listener of the tunnel daemon, in-process (relays off, lite on
//! 127.0.0.1:0): pair, operator calls, a large result across several
//! records, a tool refusal, then revoke. Operator streams run a stand-in
//! operator server (python3), so nothing touches real projects.
//!
//! `make -C sdk/c test` runs this with `JG_SDK_C_POSIX` set to the example
//! it built; without it the test builds the example with make itself.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use jg_tunnel::daemon::{Answer, Daemon, DaemonConfig};
use jg_tunnel::mode::Mode;
use jg_tunnel::store::{Devices, TunnelDir};
use jg_tunnel::tokio;
use jg_tunnel::Relay;

/// MCP over stdio: tools echo their name, arguments, mode and device;
/// `task_list` has two tasks waiting for approval; `big` answers 12 000 (`huge` 30 000)
/// characters; `refuse_me` answers isError.
const FAKE_OPERATOR: &str = r#"#!/usr/bin/env python3
import json, os, sys
mode = sys.argv[sys.argv.index("--mode") + 1]
device = os.environ.get("JG_TUNNEL_DEVICE", "")
def out(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()
def text(t, err=False):
    return {"content": [{"type": "text", "text": t}], "isError": err}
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
        # A notification before the answer: the client must skip it.
        out({"jsonrpc": "2.0", "method": "notifications/message", "params": {"data": "hi"}})
    elif meth == "tools/call":
        name, args = p["name"], p.get("arguments") or {}
        if name == "task_list":
            tasks = [{"id": "menu", "title": "Add a menu \u00e9", "status": "approval"},
                     {"id": "later", "title": "Second", "status": "approval"}]
            r = text(json.dumps(tasks))
        elif name == "big":
            r = text("x" * 12000)
        elif name == "huge":
            r = text("x" * 30000)
        elif name == "refuse_me":
            r = text("refuse_me refused: not allowed", True)
        elif name == "events_wait":
            r = text(json.dumps({"cursor": "c1", "events": [{"kind": "task.done"}], "args": args}))
        else:
            r = text(json.dumps({"tool": name, "arguments": args, "mode": mode, "device": device}))
    else:
        out({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no method " + meth}})
        continue
    out({"jsonrpc": "2.0", "id": m["id"], "result": r})
"#;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The POSIX example: from `make -C sdk/c test`, or built here.
fn example() -> PathBuf {
    if let Some(p) = std::env::var_os("JG_SDK_C_POSIX") {
        return PathBuf::from(p);
    }
    let dir = repo().join("sdk/c");
    let st = Command::new("make")
        .arg("-C")
        .arg(&dir)
        .arg("build/jg-posix")
        .status()
        .expect("make");
    assert!(st.success(), "building the C SDK example failed");
    dir.join("build/jg-posix")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

struct Run {
    bin: PathBuf,
    key: PathBuf,
    addr: String,
    host_id: String,
}

impl Run {
    fn run(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(&self.bin);
        cmd.arg("--addr")
            .arg(&self.addr)
            .arg("--host-id")
            .arg(&self.host_id)
            .arg("--key")
            .arg(&self.key)
            .args(args);
        cmd.output().expect("run jg-posix")
    }

    /// Runs and expects exit 0; returns stdout.
    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(
            o.status.success(),
            "jg-posix {args:?}: {:?}\nstdout: {out}\nstderr: {}",
            o.status,
            String::from_utf8_lossy(&o.stderr)
        );
        out
    }

    /// Runs and expects exit `code`; returns stderr.
    fn fails(&self, args: &[&str], code: i32) -> String {
        let o = self.run(args);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(
            o.status.code(),
            Some(code),
            "jg-posix {args:?}\nstdout: {}\nstderr: {err}",
            String::from_utf8_lossy(&o.stdout)
        );
        err
    }
}

#[test]
fn c_sdk_pairs_calls_and_is_revoked_over_lite() {
    let bin = example();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let t = tempfile::tempdir().unwrap();
    let op = t.path().join("fake-jonggrang");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&op, FAKE_OPERATOR).unwrap();
        std::fs::set_permissions(&op, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let dir = TunnelDir::new(t.path().join("tunnel"));
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.approve_timeout = Duration::from_secs(20);
    cfg.exe = op;
    cfg.lite = vec!["127.0.0.1:0".parse().unwrap()];
    let d: Daemon = rt.block_on(Daemon::start(cfg)).unwrap();
    let r = Run {
        bin,
        key: t.path().join("device.key"),
        addr: d.lite_addrs()[0].to_string(),
        host_id: hex(d.id().as_bytes()),
    };

    // The key file is created on first use; the id is its public key.
    let id = r.ok(&["id"]).trim().to_string();
    assert_eq!(id.len(), 64, "{id}");
    assert_eq!(r.ok(&["id"]).trim(), id, "the key is reused");

    // Not paired yet: refused with code 1.
    let err = r.fails(&["status"], 3);
    assert!(err.contains("refused (1)"), "{err}");

    // Pair, approving at the host (the code works without its dash).
    let mut offer = d.offer_pair(Mode::Control, None, Duration::from_secs(60));
    let code = offer.code.replace('-', "").to_ascii_lowercase();
    let approver = rt.spawn(async move {
        let a = offer.requests.recv().await.unwrap();
        let name = a.name.clone();
        a.answer(Answer::Approve);
        name
    });
    let out = r.ok(&["pair", &code, "esp32 test"]);
    assert!(
        out.starts_with("paired mode=control expires=0 device="),
        "{out}"
    );
    assert!(out.contains(&id), "{out}");
    assert_eq!(rt.block_on(approver).unwrap(), "esp32 test");
    let devices = Devices::load(&dir.devices()).unwrap();
    assert_eq!(
        devices.get(&id).expect("saved under the hex id").name,
        "esp32 test"
    );

    // Operator calls.
    let out = r.ok(&["status"]);
    assert!(out.contains("\"tool\": \"team_status\""), "{out}");
    assert!(out.contains("\"mode\": \"control\""), "{out}");
    assert!(
        out.contains("esp32 test ("),
        "the host names the device: {out}"
    );
    let out = r.ok(&["--project", "demo", "reviews"]);
    assert!(
        out.contains("\"menu\"") && out.contains("Add a menu \\u00e9"),
        "{out}"
    );
    let out = r.ok(&["--project", "demo", "approve-oldest"]);
    assert!(out.contains("\"tool\": \"review_approve\""), "{out}");
    assert!(
        out.contains("\"task\": \"menu\"") && out.contains("\"project\": \"demo\""),
        "{out}"
    );
    assert!(
        out.contains("\"note\": \"approved from jg-posix\""),
        "{out}"
    );
    let out = r.ok(&["reject", "menu", "tests \"fail\"\nagain"]);
    assert!(
        out.contains("\"reason\": \"tests \\\"fail\\\"\\nagain\""),
        "{out}"
    );
    let out = r.ok(&["events", "c0"]);
    assert!(
        out.contains("\"cursor\": \"c1\"") && out.contains("\"timeout\": 5"),
        "{out}"
    );
    let out = r.ok(&["call", "task_add", "{\"id\":\"x\",\"title\":\"T\"}"]);
    assert!(out.contains("\"title\": \"T\""), "{out}");
    // 12 000 bytes cross several 4 KiB records; 30 000 do not fit the
    // example's 16 KiB line buffer: a clean error, not a crash.
    let out = r.ok(&["call", "big"]);
    assert_eq!(out.trim_end().len(), 12000);
    let err = r.fails(&["call", "huge"], 4);
    assert!(err.contains("too large"), "{err}");
    let err = r.fails(&["call", "refuse_me"], 1);
    assert!(err.contains("not allowed"), "{err}");

    // Revoke: the next connection is refused.
    let mut devices = Devices::load(&dir.devices()).unwrap();
    devices.remove(&id).unwrap();
    devices.save(&dir.devices()).unwrap();
    d.reload().unwrap();
    let err = r.fails(&["status"], 3);
    assert!(err.contains("refused (1)"), "{err}");

    // The wrong host key never finishes the handshake.
    let wrong = Run {
        host_id: id.clone(),
        ..r
    };
    wrong.fails(&["status"], 4);

    rt.block_on(d.shutdown());
}

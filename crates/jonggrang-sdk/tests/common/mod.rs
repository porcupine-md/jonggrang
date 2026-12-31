//! A host for the API tests: the real tunnel daemon (jg-tunnel), in-process,
//! relays off, whose operator streams run a stand-in operator server driven
//! by the API spec (docs/api/jonggrang-api.json): it lists and refuses tools
//! per mode exactly as the spec says, answers a control-mode confirm tool
//! with the "nobody attached" denial (no candi here; announced first with a
//! confirm_pending notification), and otherwise returns
//! the tool's spec example (or an echo when the spec has none). Every call's
//! arguments are appended to a log the test reads back.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use jg_tunnel::daemon::{Daemon, DaemonConfig};
use jg_tunnel::store::TunnelDir;
use jg_tunnel::Relay;

const SPEC_OPERATOR: &str = r#"#!/usr/bin/env python3
import json, os, sys
mode = sys.argv[sys.argv.index("--mode") + 1]
spec = json.load(open(@SPEC@))["operator"]
tools = {t["name"]: t for t in spec["tools"]}
log = @LOG@
def out(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()
def text(t, err=False, code=None):
    r = {"content": [{"type": "text", "text": t}], "isError": err}
    if code:
        r["jonggrang"] = {"code": code}
    return r
device = os.environ.get("JG_TUNNEL_DEVICE")
asks = 0
for line in sys.stdin:
    if not line.strip():
        continue
    m = json.loads(line)
    if "id" not in m:
        continue
    meth, p = m.get("method"), m.get("params") or {}
    if meth == "initialize":
        r = {"protocolVersion": p["protocolVersion"], "capabilities": {"tools": {}},
             "serverInfo": {"name": "spec-operator", "version": "0"},
             "instructions": "client=" + p["clientInfo"]["name"],
             "jonggrang": {"mode": mode, "session": "default", "projects": [], "sessions": [],
                           "candi_call": False, "confirm_timeout": 120, "device": device}}
    elif meth == "ping":
        r = {}
    elif meth == "tools/list":
        r = {"tools": [{"name": n, "description": t["description"], "inputSchema": t["inputSchema"]}
                       for n, t in tools.items() if mode in t["modes"]]}
    elif meth == "tools/call":
        name, args = p["name"], p.get("arguments") or {}
        with open(log, "a") as f:
            f.write(json.dumps({"tool": name, "arguments": args, "mode": mode}) + "\n")
        t = tools.get(name)
        if t is None:
            r = text("unknown tool: " + name, True, "unknown_tool")
        elif mode not in t["modes"]:
            if mode == "read-only":
                r = text(name + " refused: this operator server runs in read-only mode", True, "mode")
            else:
                r = text("unknown tool: " + name, True, "unknown_tool")
        elif mode == "control" and t["confirm"]["control"] == "always":
            asks += 1
            cid = "spec-%d" % asks
            out({"jsonrpc": "2.0", "method": "notifications/jonggrang/confirm_pending",
                 "params": {"id": cid, "request": m["id"], "tool": name, "why": "spec", "secs": 120}})
            r = text(name + " denied: nobody attached to confirm (no candi client is attached to the session)", True, "confirm_nobody")
            r["jonggrang"]["confirm"] = {"id": cid, "outcome": "no_confirmer"}
        elif name == "host_info":
            info = {"host": "spec", "version": "0", "os": "linux", "arch": "x86_64",
                    "uptime_secs": 1, "mode": mode}
            if mode != "read-only":
                info["device"] = device
                info["paired_devices"] = []
            r = text(json.dumps(info))
        else:
            ex = t["result"].get("example")
            if ex is None:
                r = text(json.dumps({"tool": name, "arguments": args}))
            elif isinstance(ex, str):
                r = text(ex)
            else:
                r = text(json.dumps(ex))
    else:
        out({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no method " + meth}})
        continue
    out({"jsonrpc": "2.0", "id": m["id"], "result": r})
"#;

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn spec_path() -> PathBuf {
    repo().join("docs/api/jonggrang-api.json")
}

pub fn spec() -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(spec_path()).unwrap()).unwrap()
}

pub struct SpecHost {
    pub t: tempfile::TempDir,
    pub d: Daemon,
    pub dir: TunnelDir,
    pub log: PathBuf,
}

impl SpecHost {
    /// The calls the operator servers saw, oldest first.
    pub fn calls(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The last call of `tool`.
    pub fn last(&self, tool: &str) -> serde_json::Value {
        self.calls()
            .into_iter()
            .rev()
            .find(|c| c["tool"] == tool)
            .unwrap_or_else(|| panic!("no {tool} call in {:?}", self.calls()))
    }
}

/// Starts the host; `lite`: also on the lite transport at 127.0.0.1.
pub async fn spec_host(lite: bool) -> SpecHost {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("calls.jsonl");
    let q = |p: &Path| serde_json::to_string(&p.to_string_lossy()).unwrap();
    let script = SPEC_OPERATOR
        .replace("@SPEC@", &q(&spec_path()))
        .replace("@LOG@", &q(&log));
    let exe = t.path().join("spec-jonggrang");
    std::fs::write(&exe, script).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let dir = TunnelDir::new(t.path().join("tunnel"));
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.approve_timeout = Duration::from_secs(20);
    if lite {
        cfg.lite = vec!["127.0.0.1:0".parse().unwrap()];
    }
    cfg.exe = exe;
    let d = Daemon::start(cfg).await.unwrap();
    SpecHost { t, d, dir, log }
}

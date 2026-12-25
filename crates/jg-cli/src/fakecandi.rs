//! Test-only fake candi server: answers every request on a Unix socket with
//! a handler, records the requests. Enough of the protocol for the engine
//! (NDJSON, one request per connection).
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What the handler returns: `Ok(result)` or `Err((code, message))`.
pub type Reply = Result<Value, (&'static str, String)>;

pub struct FakeCandi {
    pub socket: PathBuf,
    pub requests: Arc<Mutex<Vec<Value>>>,
    /// The short dir holding `socket` when `<dir>/candi.sock` is too long.
    _short: Option<tempfile::TempDir>,
}

/// Longest socket path we bind: macOS `sun_path` is 104 bytes (with NUL).
const MAX_SOCKET: usize = 100;

impl FakeCandi {
    /// Serve at `<dir>/candi.sock` forever (the thread dies with the test),
    /// or in a short dir under /tmp when that path would not fit in
    /// `sun_path` (a long `$TMPDIR`, as on macOS): use `socket`.
    pub fn start(
        dir: &Path,
        handler: impl Fn(&str, &Value) -> Reply + Send + 'static,
    ) -> FakeCandi {
        let mut socket = dir.join("candi.sock");
        let mut short = None;
        if socket.as_os_str().len() > MAX_SOCKET {
            let t = tempfile::Builder::new()
                .prefix("jgfc")
                .tempdir_in("/tmp")
                .unwrap();
            socket = t.path().join("candi.sock");
            short = Some(t);
        }
        let listener = UnixListener::bind(&socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                let method = req["method"].as_str().unwrap_or("").to_string();
                let reply = match handler(&method, &req["params"]) {
                    Ok(r) => json!({"id": req["id"], "result": r}),
                    Err((code, message)) => {
                        json!({"id": req["id"], "error": {"code": code, "message": message}})
                    }
                };
                log.lock().unwrap().push(req);
                let mut out = stream;
                let _ = out.write_all(format!("{reply}\n").as_bytes());
            }
        });
        FakeCandi {
            socket,
            requests,
            _short: short,
        }
    }

    /// Requests with this method, in order.
    pub fn calls(&self, method: &str) -> Vec<Value> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["method"] == method)
            .cloned()
            .collect()
    }

    /// Point a project at this server the way `up` does (runtime.json).
    pub fn record_for(&self, root: &Path) {
        std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
        std::fs::write(
            crate::link::runtime_file(root),
            json!({"socket": self.socket}).to_string(),
        )
        .unwrap();
    }
}

/// An `agent.get` result for pane `pane`.
pub fn agent_info(pane: &str, status: &str, name: Option<&str>, interactive: bool) -> Value {
    let mut a = json!({
        "terminal_id": "t1", "agent_status": status, "workspace_id": "w1",
        "tab_id": "w1:t1", "pane_id": pane, "focused": false, "revision": 1,
        "agent": "claude",
    });
    if let Some(n) = name {
        a["name"] = json!(n);
    }
    if interactive {
        a["interactive_ready"] = json!(true);
    }
    json!({"type": "agent_info", "agent": a})
}

// Replies built from real candi responses (jg_runtime::fixtures), with the
// ids swapped in. Fakes must answer in candi's real shapes: a hand-written
// `{"created_tab": …}` once hid that candi nests it under `move_result`.

/// A real `pane.move` result: `pane` now in `tab`; `created` is the new
/// tab's id for a move to `{"type":"new_tab"}`.
pub fn pane_move(pane: &str, tab: &str, created: Option<&str>) -> Value {
    use jg_runtime::fixtures::{value, PANE_MOVE_NEW_TAB, PANE_MOVE_TAB};
    let mut v = value(if created.is_some() {
        PANE_MOVE_NEW_TAB
    } else {
        PANE_MOVE_TAB
    });
    let m = &mut v["move_result"];
    m["pane"]["pane_id"] = json!(pane);
    m["pane"]["tab_id"] = json!(tab);
    m["previous_pane_id"] = json!(pane);
    m["focused_pane_id"] = json!(pane);
    if let Some(t) = created {
        m["created_tab"]["tab_id"] = json!(t);
    }
    if let Some(o) = m.as_object_mut() {
        o.remove("closed_tab_id");
    }
    v
}

/// A real `pane.split` result for the new pane `pane` in `tab`.
pub fn pane_split(pane: &str, tab: &str) -> Value {
    let mut v = jg_runtime::fixtures::value(jg_runtime::fixtures::PANE_SPLIT);
    v["pane"]["pane_id"] = json!(pane);
    v["pane"]["tab_id"] = json!(tab);
    v
}

/// A real `tab.create` result: tab `tab` with root pane `pane`.
pub fn tab_create(tab: &str, pane: &str) -> Value {
    let mut v = jg_runtime::fixtures::value(jg_runtime::fixtures::TAB_CREATE);
    v["tab"]["tab_id"] = json!(tab);
    v["root_pane"]["pane_id"] = json!(pane);
    v["root_pane"]["tab_id"] = json!(tab);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_keep_the_real_shapes() {
        let m = pane_move("p2", "t9", Some("t9"));
        assert_eq!(m["type"], "pane_move");
        assert_eq!(m["move_result"]["created_tab"]["tab_id"], "t9");
        assert!(m["created_tab"].is_null());
        assert!(pane_move("p2", "t1", None)["move_result"]["created_tab"].is_null());
        assert_eq!(pane_split("p4", "t1")["pane"]["pane_id"], "p4");
        let t = tab_create("t3", "p7");
        assert_eq!(
            (
                t["tab"]["tab_id"].as_str(),
                t["root_pane"]["pane_id"].as_str()
            ),
            (Some("t3"), Some("p7"))
        );
    }
}

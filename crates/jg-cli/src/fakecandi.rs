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
}

impl FakeCandi {
    /// Serve at `<dir>/candi.sock` forever (the thread dies with the test).
    pub fn start(
        dir: &Path,
        handler: impl Fn(&str, &Value) -> Reply + Send + 'static,
    ) -> FakeCandi {
        let socket = dir.join("candi.sock");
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
        FakeCandi { socket, requests }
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

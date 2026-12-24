//! `jonggrang layout` against a fake candi socket: park every pane but the
//! first (in one temporary tab), then move them back in the order `jg_runtime::layout::plan` asks.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread;

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .env_remove("HERDR_SOCKET_PATH")
        .output()
        .expect("spawn jonggrang")
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let ok = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(d.path())
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}");
    };
    ok(&["init", "-q"]);
    ok(&["config", "user.email", "t@example.com"]);
    ok(&["config", "user.name", "T"]);
    let o = run(d.path(), &["up", "--no-start"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    d
}

/// One-request-per-connection candi, same shape as `fakecandi`.
struct Fake {
    requests: Arc<Mutex<Vec<Value>>>,
}

impl Fake {
    fn start(dir: &Path) -> Fake {
        let socket = dir.join("candi.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                let method = req["method"].as_str().unwrap_or("");
                let result = match method {
                    "ping" => json!({}),
                    "tab.list" => json!({"tabs": [{
                        "tab_id": "t1", "workspace_id": "w1", "label": "team"
                    }]}),
                    "pane.list" => json!({"panes": [
                        {"pane_id": "p1", "tab_id": "t1", "workspace_id": "w1",
                         "label": "lead", "focused": true},
                        {"pane_id": "p2", "tab_id": "t1", "workspace_id": "w1",
                         "label": "worker-1", "focused": false},
                        {"pane_id": "p3", "tab_id": "t1", "workspace_id": "w1",
                         "label": "worker-2", "focused": false},
                        {"pane_id": "p9", "tab_id": "t1", "workspace_id": "w1",
                         "label": "board", "focused": false}
                    ]}),
                    // candi's real reply (captured), ids swapped in.
                    "pane.move" => {
                        let d = &req["params"]["destination"];
                        let new_tab = d["type"] == "new_tab";
                        let mut r = jg_runtime::fixtures::value(if new_tab {
                            jg_runtime::fixtures::PANE_MOVE_NEW_TAB
                        } else {
                            jg_runtime::fixtures::PANE_MOVE_TAB
                        });
                        let tab = if new_tab {
                            json!("tpark")
                        } else {
                            d["tab_id"].clone()
                        };
                        r["move_result"]["pane"]["pane_id"] = req["params"]["pane_id"].clone();
                        r["move_result"]["pane"]["tab_id"] = tab.clone();
                        if new_tab {
                            r["move_result"]["created_tab"]["tab_id"] = tab;
                        }
                        r
                    }
                    _ => json!({"type": "ok"}),
                };
                log.lock().unwrap().push(req.clone());
                let reply = json!({"id": req["id"], "result": result});
                let _ = stream.write_all(format!("{reply}\n").as_bytes());
            }
        });
        std::fs::create_dir_all(dir.join(".jonggrang")).unwrap();
        std::fs::write(
            dir.join(".jonggrang/runtime.json"),
            json!({"socket": socket, "board_pane": "p9"}).to_string(),
        )
        .unwrap();
        Fake { requests }
    }

    fn calls(&self, method: &str) -> Vec<Value> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["method"] == method)
            .cloned()
            .collect()
    }
}

/// Moves into the team tab t1 (not the parking tab).
fn placed(moves: &[Value]) -> Vec<(String, String, String)> {
    moves
        .iter()
        .filter(|m| m["params"]["destination"]["tab_id"] == "t1")
        .map(|m| {
            let d = &m["params"]["destination"];
            (
                m["params"]["pane_id"].as_str().unwrap().to_string(),
                d["split"].as_str().unwrap().to_string(),
                d["target_pane_id"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// Panes moved into the parking tab after the first opened it.
fn parked_joined(moves: &[Value]) -> Vec<String> {
    moves
        .iter()
        .filter(|m| m["params"]["destination"]["tab_id"] == "tpark")
        .map(|m| m["params"]["pane_id"].as_str().unwrap().to_string())
        .collect()
}

/// Register the team's agents on their panes, as `up` does.
fn register_team(root: &Path) {
    for args in [
        &[
            "agent", "register", "--name", "lead", "--role", "lead", "--pane", "p1",
        ][..],
        &["agent", "register", "--name", "worker-1", "--pane", "p2"][..],
        &["agent", "register", "--name", "worker-2", "--pane", "p3"][..],
    ] {
        let o = run(root, args);
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

fn write_team(root: &Path, layout: &str, board: &str) {
    std::fs::write(
        root.join("jonggrang.yaml"),
        format!(
            "placement: pane\ntabs:\n  - name: team\n    layout: {layout}\n    board: {board}\n  - name: files\n    kind: files\n  - name: git\n    kind: git\nagents:\n  - {{name: lead, role: lead, harness: claude, tab: team}}\n  - {{name: worker-1, harness: claude, tab: team}}\n  - {{name: worker-2, harness: pi, tab: team}}\n"
        ),
    )
    .unwrap();
}

#[test]
fn layout_without_a_preset_prints_the_current_one() {
    let d = project();
    let o = run(d.path(), &["layout", "team"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "main-top");
}

#[test]
fn main_top_to_columns_and_rows_to_grid() {
    let d = project();
    let fake = Fake::start(d.path());
    write_team(d.path(), "main-top", "right");
    register_team(d.path());
    let o = run(d.path(), &["layout", "team", "columns"]);
    assert!(
        o.status.success(),
        "stdout {}\nstderr {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let moves = fake.calls("pane.move");
    let parked: Vec<&str> = moves
        .iter()
        .filter(|m| m["params"]["destination"]["type"] == "new_tab")
        .map(|m| m["params"]["pane_id"].as_str().unwrap())
        .collect();
    assert_eq!(parked, ["p2"]);
    assert_eq!(parked_joined(&moves), ["p3", "p9"]);
    // columns, board right: board beside the lead, then the workers in a row.
    assert_eq!(
        placed(&moves),
        [
            ("p9".into(), "right".into(), "p1".into()),
            ("p2".into(), "right".into(), "p1".into()),
            ("p3".into(), "right".into(), "p2".into()),
        ]
    );
    let focus = fake.calls("pane.focus");
    assert_eq!(focus.last().unwrap()["params"]["pane_id"], "p1");
    // Not saved, but `layout team` prints the running preset.
    let o = run(d.path(), &["layout", "team"]);
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "columns");
    let yaml = std::fs::read_to_string(d.path().join("jonggrang.yaml")).unwrap();
    assert!(yaml.contains("layout: main-top"), "{yaml}");

    write_team(d.path(), "rows", "right");
    let before = fake.calls("pane.move").len();
    let o = run(d.path(), &["layout", "team", "grid"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let moves = fake.calls("pane.move");
    let grid = &moves[before..];
    let parked: Vec<&str> = grid
        .iter()
        .filter(|m| m["params"]["destination"]["type"] == "new_tab")
        .map(|m| m["params"]["pane_id"].as_str().unwrap())
        .collect();
    assert_eq!(parked, ["p2"]);
    assert_eq!(parked_joined(grid), ["p3", "p9"]);
    // near-square grid of 3, board on the right of the lead.
    assert_eq!(
        placed(grid),
        [
            ("p9".into(), "right".into(), "p1".into()),
            ("p3".into(), "down".into(), "p1".into()),
            ("p2".into(), "right".into(), "p1".into()),
        ]
    );
}

#[test]
fn save_writes_the_preset() {
    let d = project();
    let _fake = Fake::start(d.path());
    write_team(d.path(), "main-top", "right");
    let o = run(
        d.path(),
        &["layout", "team", "columns", "--board", "bottom", "--save"],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let yaml = std::fs::read_to_string(d.path().join("jonggrang.yaml")).unwrap();
    assert!(yaml.contains("layout: columns"), "{yaml}");
    assert!(yaml.contains("board: bottom"), "{yaml}");
}

//! `jonggrang agent add|stop` against a fake candi session (the one `up`
//! records in runtime.json): board p0, lead p1, worker-1 p2 in tab t1 "team".
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

mod common;

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn fixture(f: &str) -> Value {
    jg_runtime::fixtures::value(f)
}

/// A small stateful candi: panes start in tab t1; `pane.split` adds one,
/// `pane.close` removes it, `pane.move` changes its tab. Every request is recorded.
struct Fake {
    requests: Arc<Mutex<Vec<Value>>>,
    state: Arc<Mutex<FakeState>>,
}

struct FakeState {
    panes: Vec<(String, String)>,
    tabs: Vec<(String, String)>,
    next_pane: u32,
    next_tab: u32,
}

impl Fake {
    fn start(socket: &Path) -> Fake {
        let listener = UnixListener::bind(socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let state = Arc::new(Mutex::new(FakeState {
            panes: vec![
                ("p0".into(), "t1".into()),
                ("p1".into(), "t1".into()),
                ("p2".into(), "t1".into()),
            ],
            tabs: vec![("t1".into(), "team".into())],
            next_pane: 3,
            next_tab: 2,
        }));
        let live = state.clone();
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
                let p = &req["params"];
                let reply = match req["method"].as_str().unwrap_or("") {
                    // candi_name: a free name answers not found.
                    "agent.get" => {
                        json!({"id": req["id"], "error": {"code": "agent_not_found", "message": "no"}})
                    }
                    "pane.list" => {
                        let st = live.lock().unwrap();
                        let ps: Vec<Value> = st
                            .panes
                            .iter()
                            .map(|(id, tab)| {
                                json!({"pane_id": id, "tab_id": tab, "workspace_id": "w1"})
                            })
                            .collect();
                        json!({"id": req["id"], "result": {"panes": ps}})
                    }
                    "tab.list" => {
                        let st = live.lock().unwrap();
                        let tabs: Vec<Value> = st
                            .tabs
                            .iter()
                            .map(|(id, label)| {
                                json!({"tab_id": id, "workspace_id": "w1", "label": label})
                            })
                            .collect();
                        json!({"id": req["id"], "result": {"tabs": tabs}})
                    }
                    "pane.split" => {
                        let mut st = live.lock().unwrap();
                        let id = format!("p{}", st.next_pane);
                        st.next_pane += 1;
                        st.panes.push((id.clone(), "t1".into()));
                        let mut r = fixture(jg_runtime::fixtures::PANE_SPLIT);
                        r["pane"]["pane_id"] = json!(id);
                        r["pane"]["tab_id"] = json!("t1");
                        json!({"id": req["id"], "result": r})
                    }
                    // As candi: an unknown pane is an error; a live one runs
                    // its harness (never a real pid: refused without --force).
                    m @ ("pane.process_info" | "pane.get") => {
                        let id = p["pane_id"].as_str().unwrap_or("");
                        if !live.lock().unwrap().panes.iter().any(|(x, _)| x == id) {
                            json!({"id": req["id"], "error": {"code": "pane_not_found", "message": "no"}})
                        } else if m == "pane.get" {
                            json!({"id": req["id"], "result": {"type": "ok"}})
                        } else {
                            json!({"id": req["id"], "result": {"process_info": {
                                "foreground_processes": [{"pid": 999_999_999u64, "name": "claude"}]
                            }}})
                        }
                    }
                    "pane.close" => {
                        let id = p["pane_id"].as_str().unwrap_or("").to_string();
                        live.lock().unwrap().panes.retain(|(x, _)| *x != id);
                        json!({"id": req["id"], "result": {"type": "ok"}})
                    }
                    "pane.move" => {
                        let mut st = live.lock().unwrap();
                        let pane = p["pane_id"].as_str().unwrap_or("").to_string();
                        let dest = &p["destination"];
                        let from = st
                            .panes
                            .iter()
                            .find(|(x, _)| *x == pane)
                            .map(|(_, t)| t.clone());
                        let created = if dest["type"] == "new_tab" {
                            let id = format!("t{}", st.next_tab);
                            st.next_tab += 1;
                            let label = dest["label"].as_str().unwrap_or("").to_string();
                            st.tabs.push((id.clone(), label));
                            if let Some(row) = st.panes.iter_mut().find(|(x, _)| *x == pane) {
                                row.1 = id.clone();
                            }
                            Some(id)
                        } else {
                            let tab = dest["tab_id"].as_str().unwrap_or("t1").to_string();
                            if let Some(row) = st.panes.iter_mut().find(|(x, _)| *x == pane) {
                                row.1 = tab;
                            }
                            None
                        };
                        // As candi: a tab closes when its last pane leaves.
                        let closed = from.filter(|t| !st.panes.iter().any(|(_, x)| x == t));
                        if let Some(t) = &closed {
                            st.tabs.retain(|(x, _)| x != t);
                        }
                        let to = st
                            .panes
                            .iter()
                            .find(|(x, _)| *x == pane)
                            .map(|(_, t)| t.clone());
                        // Real reply shapes (captured from candi).
                        let mut r = fixture(if created.is_some() {
                            jg_runtime::fixtures::PANE_MOVE_NEW_TAB
                        } else {
                            jg_runtime::fixtures::PANE_MOVE_TAB
                        });
                        let m = &mut r["move_result"];
                        m["pane"]["pane_id"] = json!(pane);
                        m["pane"]["tab_id"] = json!(to);
                        m["created_tab"]["tab_id"] = json!(created);
                        m["closed_tab_id"] = json!(closed);
                        if created.is_none() {
                            m.as_object_mut().unwrap().remove("created_tab");
                        }
                        json!({"id": req["id"], "result": r})
                    }
                    _ => json!({"id": req["id"], "result": {"type": "ok"}}),
                };
                log.lock().unwrap().push(req);
                let mut out = stream;
                let _ = out.write_all(format!("{reply}\n").as_bytes());
            }
        });
        Fake { requests, state }
    }

    fn tab_of(&self, pane: &str) -> Option<String> {
        self.state
            .lock()
            .unwrap()
            .panes
            .iter()
            .find(|(id, _)| id == pane)
            .map(|(_, tab)| tab.clone())
    }

    fn tab_label(&self, tab: &str) -> Option<String> {
        self.state
            .lock()
            .unwrap()
            .tabs
            .iter()
            .find(|(id, _)| id == tab)
            .map(|(_, label)| label.clone())
    }

    /// Move `pane` into tab `tab` (created with `label` if new), as a failed
    /// relayout would have left it. Empty tabs close, as in candi.
    fn scatter(&self, pane: &str, tab: &str, label: &str) {
        let mut st = self.state.lock().unwrap();
        if !st.tabs.iter().any(|(t, _)| t == tab) {
            st.tabs.push((tab.into(), label.into()));
        }
        if let Some(row) = st.panes.iter_mut().find(|(x, _)| x == pane) {
            row.1 = tab.into();
        }
        let used: Vec<String> = st.panes.iter().map(|(_, t)| t.clone()).collect();
        st.tabs.retain(|(t, _)| used.contains(t));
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

struct Proj {
    dir: tempfile::TempDir,
    fake: Fake,
}

impl Proj {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn run(&self, agent: Option<&str>, args: &[&str]) -> Output {
        self.run_env(agent, args, &[])
    }

    fn run_env(&self, agent: Option<&str>, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut c = Command::new(BIN);
        c.envs(env.iter().copied());
        c.args(args)
            .current_dir(self.root())
            .env("JG_ROOT", self.root())
            .env("NO_COLOR", "1")
            .env("CANDI_SOCKET_PATH", self.root().join("candi.sock"))
            .env("XDG_CONFIG_HOME", self.root().join(".xdg"))
            .env_remove("JG_AGENT")
            .env_remove("CANDI_SESSION");
        if let Some(a) = agent {
            c.env("JG_AGENT", a);
        }
        c.output().expect("spawn jonggrang")
    }

    fn ok(&self, agent: Option<&str>, args: &[&str]) -> String {
        let o = self.run(agent, args);
        assert!(
            o.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn json(&self, agent: Option<&str>, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(agent, args)).unwrap()
    }

    /// The next inbox batch of `agent` (text).
    fn inbox(&self, agent: &str) -> String {
        let v = self.json(Some(agent), &["link", "inbox", "--json"]);
        v["batch"].as_str().unwrap_or_default().to_string()
    }
}

/// An initialised project with a running team: lead (p1) and worker-1 (p2).
fn team() -> Proj {
    // Short: the fake candi binds `<dir>/candi.sock`.
    let dir = common::short_tempdir();
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "T"]);
    let fake = Fake::start(&dir.path().join("candi.sock"));
    let p = Proj { dir, fake };
    p.ok(None, &["up", "--no-start"]);
    // Agents share the `team` tab here (tab placement: placement's own tests).
    let f = p.root().join("jonggrang.yaml");
    let yaml = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, format!("placement: pane\n{yaml}")).unwrap();
    std::fs::write(
        p.root().join(".jonggrang/runtime.json"),
        json!({"socket": p.root().join("candi.sock"), "session": "s1",
               "workspace": "w1", "board_pane": "p0"})
        .to_string(),
    )
    .unwrap();
    p.ok(
        None,
        &[
            "agent", "register", "--name", "lead", "--role", "lead", "--pane", "p1",
        ],
    );
    p.ok(
        None,
        &["agent", "register", "--name", "worker-1", "--pane", "p2"],
    );
    p
}

#[test]
fn add_spawns_kicks_off_relayouts_saves_and_announces() {
    let p = team();
    let v = p.json(
        None,
        &["--json", "agent", "add", "--harness", "pi", "--save"],
    );
    // worker-1 is taken (ledger): worker-2.
    assert_eq!(v["name"], "worker-2", "{v}");
    assert_eq!(v["id"], "a3");
    assert_eq!(v["tab"], "team");
    let pane = v["pane_id"].as_str().unwrap().to_string();
    // Spawned beside the tab's last agent with its own JG_AGENT, then started.
    let split = &p.fake.calls("pane.split")[0]["params"];
    assert_eq!(split["target_pane_id"], "p2");
    assert_eq!(split["env"]["JG_AGENT"], "a3");
    let start = &p.fake.calls("agent.start")[0]["params"];
    assert_eq!(
        (start["pane_id"].as_str(), start["kind"].as_str()),
        (Some(pane.as_str()), Some("pi"))
    );
    // Registered as starting with its pane; the kickoff waits for the board.
    // (The ledger's view; `link list` would show candi's live status.)
    let st = p.json(None, &["status", "--json"]);
    let row = st["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "worker-2")
        .unwrap();
    assert_eq!(
        (row["status"].as_str(), row["pane_id"].as_str()),
        (Some("starting"), Some(pane.as_str()))
    );
    // The tab's preset re-applied: every pane but the lead's parked, then moved back.
    let moves = p.fake.calls("pane.move");
    let parked: Vec<&str> = moves
        .iter()
        .filter(|m| m["params"]["destination"]["type"] == "new_tab")
        .map(|m| m["params"]["pane_id"].as_str().unwrap())
        .collect();
    // One temporary tab: p2 opens it, the others join it; it closes once
    // everyone is placed back.
    assert_eq!(parked, ["p2"]);
    assert_eq!(moves.len(), 6, "3 parked + 3 placed");
    assert!(
        p.fake.tab_label("t2").is_none(),
        "the temporary tab is gone"
    );
    // --save: in jonggrang.yaml, which still validates.
    let yaml = std::fs::read_to_string(p.root().join("jonggrang.yaml")).unwrap();
    assert!(yaml.contains("worker-2"), "{yaml}");
    p.ok(None, &["up", "--dry-run"]);
    // Everyone hears about it.
    for who in ["lead", "worker-1"] {
        let b = p.inbox(who);
        assert!(
            b.contains("From \"jonggrang\":\nworker-2 joined as worker (pi)"),
            "{who}: {b}"
        );
    }
    // A taken name, a lead or an unknown harness refuse.
    assert!(!p
        .run(None, &["agent", "add", "--name", "worker-1"])
        .status
        .success());
    assert!(!p
        .run(None, &["agent", "add", "--role", "lead"])
        .status
        .success());
    assert!(!p
        .run(None, &["agent", "add", "--harness", "nosuch"])
        .status
        .success());
    // max_agents caps the team (3 live agents now).
    std::fs::write(
        p.root().join("jonggrang.yaml"),
        yaml.replacen("max_agents: 6", "max_agents: 3", 1),
    )
    .unwrap();
    let o = p.run(None, &["agent", "add"]);
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("team is at max_agents (3)"),
        "{o:?}"
    );
    // A human may pass --force; the lead's tools never do.
    let o = p.run(None, &["agent", "add", "--force", "--name", "over-cap"]);
    assert!(
        !String::from_utf8_lossy(&o.stderr).contains("team is at max_agents"),
        "--force must skip the cap: {o:?}"
    );
}

/// Agent panes are spawned with secret-looking variables removed (by
/// pattern, at pane creation and again in the shell at agent.start): never
/// the harness's own keys, what env_passthrough lists, or a value is blanked.
#[test]
fn spawned_panes_remove_secrets_except_harness_keys_and_passthrough() {
    let p = team();
    let secrets = [("GITHUB_TOKEN", "ghp_x"), ("EDITOR", "vi")];
    let words = |v: &Value| -> Vec<String> {
        v.as_str()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_string)
            .collect()
    };
    let list = |v: &Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect()
    };
    let spawn = |args: &[&str]| -> (Value, Value) {
        let o = p.run_env(None, args, &secrets);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let env = p.fake.calls("pane.split").last().unwrap()["params"]["env"].clone();
        let start = p.fake.calls("agent.start").last().unwrap()["params"].clone();
        (env, start)
    };
    // claude: everything secret-looking goes, its own keys stay.
    let (env, start) = spawn(&["agent", "add", "--harness", "claude", "--fresh", "--save"]);
    let remove = words(&env["=remove"]);
    let keep = words(&env["=keep"]);
    for pat in [
        "*TOKEN*",
        "*SECRET*",
        "*_KEY",
        "AWS_*",
        "GH_*",
        "DATABASE_URL",
    ] {
        assert!(remove.contains(&pat.to_string()), "{pat}: {env}");
    }
    assert!(keep.contains(&"ANTHROPIC_API_KEY".to_string()), "{env}");
    assert!(!keep.contains(&"OPENAI_API_KEY".to_string()), "{env}");
    // Nothing is blanked any more: no variable is sent with an empty value,
    // and nothing from this process's environment is named.
    for (k, v) in env.as_object().unwrap() {
        assert!(
            v.as_str().is_some_and(|s| !s.is_empty()),
            "{k} empty: {env}"
        );
    }
    assert!(env.get("GITHUB_TOKEN").is_none() && env.get("EDITOR").is_none());
    assert!(env["JG_AGENT"].as_str().is_some_and(|s| !s.is_empty()));
    // agent.start repeats the patterns for the shell wrapper.
    assert_eq!(list(&start["env_remove"]), remove, "{start}");
    assert_eq!(list(&start["env_keep"]), keep, "{start}");
    // env_passthrough in jonggrang.yaml; codex keeps OPENAI_API_KEY.
    let f = p.root().join("jonggrang.yaml");
    let mut yaml = std::fs::read_to_string(&f).unwrap();
    yaml.push_str("env_passthrough: [DATABASE_URL, MY_*]\n");
    std::fs::write(&f, yaml).unwrap();
    let (env, start) = spawn(&["agent", "add", "--harness", "codex", "--fresh"]);
    let keep = words(&env["=keep"]);
    for k in ["DATABASE_URL", "MY_*", "OPENAI_API_KEY"] {
        assert!(keep.contains(&k.to_string()), "{k} kept: {env}");
    }
    assert!(!keep.contains(&"ANTHROPIC_API_KEY".to_string()), "{env}");
    assert_eq!(list(&start["env_keep"]), keep);
    // A bad name in the list is refused.
    let mut yaml = std::fs::read_to_string(&f).unwrap();
    yaml.push_str("env_passthrough: [\"A B\"]\n");
    std::fs::write(
        &f,
        yaml.replace("env_passthrough: [DATABASE_URL, MY_*]\n", ""),
    )
    .unwrap();
    let o = p.run(None, &["agent", "add", "--harness", "claude", "--fresh"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("env_passthrough"));
}

#[test]
fn stop_closes_the_pane_requeues_the_task_and_announces() {
    let p = team();
    p.ok(None, &["task", "add", "--title", "x", "--paths", "src/**"]);
    p.ok(Some("worker-1"), &["task", "next"]);
    // The lead needs --force.
    let o = p.run(None, &["agent", "stop", "lead"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("--force"));

    let v = p.json(None, &["--json", "agent", "stop", "a2"]);
    assert_eq!(
        (v["name"].as_str(), v["requeued"].as_str()),
        (Some("worker-1"), Some("t1")),
        "{v}"
    );
    assert_eq!(p.fake.calls("pane.close")[0]["params"]["pane_id"], "p2");
    let t = p.json(None, &["task", "get", "t1", "--json"]);
    assert_eq!(t["status"], "queued");
    assert!(t["assignee"].is_null());
    let rows = p.json(None, &["link", "list", "--json"]);
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "worker-1")
        .unwrap();
    assert_eq!(row["pane_id"], Value::Null);
    assert!(p
        .inbox("lead")
        .contains("worker-1 left; its task t1 is back in the queue"));
    // The tab re-laid out without it: only the board is parked (lead stays).
    let parked: Vec<String> = p
        .fake
        .calls("pane.move")
        .iter()
        .filter(|m| m["params"]["destination"]["type"] == "new_tab")
        .map(|m| m["params"]["pane_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(parked, ["p0"]);
    // Stopping the lead with --force works; nothing to requeue.
    let v = p.json(None, &["--json", "agent", "stop", "lead", "--force"]);
    assert!(v["requeued"].is_null());
}

#[test]
fn hide_and_show_keep_the_pane_and_skip_it_in_layout() {
    let p = team();
    let added = p.json(
        None,
        &[
            "--json",
            "agent",
            "add",
            "--name",
            "worker-2",
            "--harness",
            "pi",
            "--save",
        ],
    );
    let pane = added["pane_id"].as_str().unwrap().to_string();
    let before = p.fake.calls("pane.move").len();
    let v = p.json(None, &["--json", "agent", "hide", "worker-2"]);
    assert_eq!(v["hidden"], true);
    assert_eq!(v["pane_id"], pane);
    let moved = p.fake.calls("pane.move");
    let hide_move = moved.iter().skip(before).find(|m| {
        m["params"]["pane_id"] == pane && m["params"]["destination"]["type"] == "new_tab"
    });
    let hide_move = hide_move.expect("hide opens the hidden tab");
    assert_eq!(hide_move["params"]["focus"], false);
    assert_eq!(hide_move["params"]["destination"]["label"], "hidden");
    let tab = p.fake.tab_of(&pane).unwrap();
    assert_eq!(p.fake.tab_label(&tab).as_deref(), Some("hidden"));
    // The process is still registered on the same pane, marked hidden.
    let list = p.json(None, &["--json", "agent", "list"]);
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "worker-2")
        .unwrap();
    assert_eq!(row["hidden"], true);
    assert_eq!(row["pane_id"], pane);
    // Layout of the team tab does not place the hidden pane.
    let lay = p.json(None, &["--json", "layout", "team", "rows"]);
    let placed = lay["panes"].as_array().unwrap();
    assert!(!placed.iter().any(|x| x == &pane), "{lay}");
    // Adding beside the tab skips the hidden pane (last visible agent is worker-1, p2).
    let extra = p.json(
        None,
        &[
            "--json",
            "agent",
            "add",
            "--name",
            "extra",
            "--harness",
            "pi",
        ],
    );
    let split = p.fake.calls("pane.split").last().unwrap().clone();
    assert_ne!(split["params"]["target_pane_id"], pane);
    assert_eq!(split["params"]["target_pane_id"], "p2");
    let _ = extra;
    // show --all brings every hidden pane back to the team tab.
    p.ok(None, &["agent", "show", "--all"]);
    let tab = p.fake.tab_of(&pane).unwrap();
    assert_eq!(p.fake.tab_label(&tab).as_deref(), Some("team"), "{tab}");
    let list = p.ok(None, &["agent", "list"]);
    assert!(
        !list
            .lines()
            .any(|l| l.contains("worker-2") && l.contains("hidden")),
        "{list}"
    );
    // Hide again and show by name.
    p.ok(None, &["agent", "hide", "worker-2"]);
    p.ok(None, &["agent", "show", "worker-2"]);
    let tab = p.fake.tab_of(&pane).unwrap();
    assert_eq!(p.fake.tab_label(&tab).as_deref(), Some("team"));
}

/// A failed relayout left panes scattered (workers in their own tabs, the
/// board in a leftover temporary tab). `layout` gathers the tab's members
/// from the ledger (an added agent that is not in jonggrang.yaml included)
/// and the board, wherever they are, and no temporary tab survives. An agent
/// hidden while its pane sat in the temporary tab is shown in its home tab.
#[test]
fn layout_and_show_gather_scattered_panes_into_the_home_tab() {
    let p = team();
    let added = p.json(
        None,
        &[
            "--json",
            "agent",
            "add",
            "--name",
            "worker-2",
            "--harness",
            "pi",
        ],
    );
    let w2 = added["pane_id"].as_str().unwrap().to_string();
    p.fake.scatter("p2", "t8", "jonggrang-relayout");
    p.fake.scatter("p0", "t8", "jonggrang-relayout");
    p.fake.scatter(&w2, "t9", "jonggrang-relayout");
    let lay = p.json(None, &["--json", "layout", "team", "rows"]);
    assert_eq!(lay["panes"], json!(["p1", "p2", w2]), "{lay}");
    for pane in ["p0", "p1", "p2", w2.as_str()] {
        assert_eq!(p.fake.tab_of(pane).as_deref(), Some("t1"), "{pane}");
    }
    let labels: Vec<String> = p
        .fake
        .state
        .lock()
        .unwrap()
        .tabs
        .iter()
        .map(|(_, l)| l.clone())
        .collect();
    assert_eq!(labels, ["team"], "no leftover temporary tab");

    p.fake.scatter(&w2, "t10", "jonggrang-relayout");
    p.ok(None, &["agent", "hide", "worker-2"]);
    let shown = p.json(None, &["--json", "agent", "show", "worker-2"]);
    assert_eq!(shown["shown"][0]["tab"], "team", "{shown}");
    assert_eq!(p.fake.tab_of(&w2).as_deref(), Some("t1"));
}

/// `restart` re-spawns a gone agent with the same id, name, harness and
/// role, and a task it still holds stays its own; it refuses while the pane
/// is alive. `forget` frees the name of a gone agent with no task, so `add
/// --name` works again; `prune` forgets every gone agent it can.
#[test]
fn add_reuses_a_gone_worker_unless_fresh_or_off() {
    let p = team();
    let add = |args: &[&str]| {
        let mut argv = vec!["--json", "agent", "add"];
        argv.extend_from_slice(args);
        p.json(None, &argv)
    };
    let who = |v: &Value| {
        (
            v["name"].as_str().unwrap().to_string(),
            v["reused"].as_bool().unwrap(),
        )
    };
    p.ok(None, &["agent", "stop", "worker-1"]);
    // Another harness than the gone claude worker-1: a new agent.
    assert_eq!(who(&add(&["--harness", "pi"])), ("worker-2".into(), false));
    // Same role (no harness asked): worker-1 restarted, same id.
    let v = add(&[]);
    assert_eq!(who(&v), ("worker-1".into(), true), "{v}");
    assert_eq!(
        (v["id"].as_str(), v["harness"].as_str()),
        (Some("a2"), Some("claude"))
    );
    let split = p.fake.calls("pane.split").last().unwrap()["params"].clone();
    assert_eq!(split["env"]["JG_AGENT"], "a2");
    assert!(p
        .inbox("lead")
        .contains("worker-1 rejoined as worker (claude)"));
    assert!(p.ok(None, &["events"]).contains("agent.restarted"));
    // --fresh never restarts: it takes the gone worker-1's name (that entry
    // is forgotten) for a new agent with a new id, so names stay small.
    p.ok(None, &["agent", "stop", "worker-1"]);
    let v = add(&["--fresh"]);
    assert_eq!(who(&v), ("worker-1".into(), false), "{v}");
    assert_ne!(v["id"].as_str(), Some("a2"), "{v}");
    // A running agent's name is never taken: the next new worker-N.
    let v = add(&["--fresh"]);
    assert_eq!(who(&v), ("worker-3".into(), false), "{v}");
    p.ok(None, &["agent", "stop", "worker-3"]);
    p.ok(None, &["agent", "forget", "worker-3"]);
    p.ok(None, &["agent", "stop", "worker-1"]);
    // A gone worker still holding a task is not picked.
    p.ok(None, &["task", "add", "--title", "x", "--paths", "src/**"]);
    p.ok(Some("worker-1"), &["task", "next"]);
    assert_eq!(who(&add(&[])), ("worker-3".into(), false));
    // reuse_gone: false always adds, but an explicit name still restarts
    // that gone agent (keeping its task).
    let file = p.root().join("jonggrang.yaml");
    let yaml = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{yaml}reuse_gone: false\n")).unwrap();
    p.ok(None, &["task", "add", "--title", "y", "--paths", "lib/**"]);
    p.ok(Some("worker-3"), &["task", "next"]);
    p.ok(None, &["agent", "stop", "worker-3"]); // requeues t2, holds nothing
    assert_eq!(who(&add(&[])), ("worker-4".into(), false));
    let v = add(&["--name", "worker-1"]);
    assert_eq!(who(&v), ("worker-1".into(), true));
    assert_eq!(v["task"], "t1");
    // A gone agent's name with another harness is refused, not reused.
    let o = p.run(
        None,
        &["agent", "add", "--name", "worker-3", "--harness", "pi"],
    );
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("worker-3 is a gone worker (claude)"),
        "{o:?}"
    );
    // On again: the lowest-numbered gone match wins.
    std::fs::write(&file, &yaml).unwrap();
    p.ok(None, &["agent", "stop", "worker-4"]);
    assert_eq!(
        who(&add(&["--harness", "claude"])),
        ("worker-3".into(), true)
    );
}

#[test]
fn restart_forget_and_prune_gone_agents() {
    let p = team();
    // Harness still runs: restart refuses (without --force), forget refuses.
    let o = p.run(None, &["agent", "restart", "worker-1"]);
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("harness still runs"),
        "{o:?}"
    );
    let o = p.run(None, &["agent", "forget", "worker-1"]);
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("not gone"),
        "{o:?}"
    );

    // worker-1's pane dies while it holds a task (no `stop`, so the task stays).
    p.ok(None, &["task", "add", "--title", "x", "--paths", "src/**"]);
    p.ok(Some("worker-1"), &["task", "next"]);
    p.fake
        .state
        .lock()
        .unwrap()
        .panes
        .retain(|(x, _)| x != "p2");
    let v = p.json(None, &["--json", "agent", "restart", "worker-1"]);
    assert_eq!(
        (v["id"].as_str(), v["name"].as_str(), v["role"].as_str()),
        (Some("a2"), Some("worker-1"), Some("worker")),
        "{v}"
    );
    assert_eq!(v["task"], "t1");
    assert_eq!(v["tab"], "team");
    let pane = v["pane_id"].as_str().unwrap().to_string();
    let split = p.fake.calls("pane.split").last().unwrap()["params"].clone();
    assert_eq!(split["env"]["JG_AGENT"], "a2");
    let start = p.fake.calls("agent.start").last().unwrap()["params"].clone();
    assert_eq!(start["pane_id"], pane.as_str());
    assert_eq!(start["kind"], "claude");
    let t = p.json(None, &["task", "get", "t1", "--json"]);
    assert_eq!(t["assignee"], "worker-1");
    assert!(p
        .inbox("lead")
        .contains("worker-1 is back as worker (claude), still on task t1"));
    let ev = p.ok(None, &["events"]);
    assert!(ev.contains("agent.restarted"), "{ev}");

    // Stopped (task requeued): forget it, and its name is free again.
    p.ok(None, &["agent", "stop", "worker-1"]);
    let v = p.json(None, &["--json", "agent", "forget", "worker-1"]);
    assert_eq!(v["id"], "a2");
    assert!(p
        .inbox("lead")
        .contains("worker-1 was removed from the team (gone)"));
    assert!(!p.ok(None, &["agent", "list"]).contains("worker-1"));
    let v = p.json(
        None,
        &[
            "--json",
            "agent",
            "add",
            "--name",
            "worker-1",
            "--harness",
            "pi",
        ],
    );
    assert_eq!(v["name"], "worker-1");
    assert_eq!(v["id"], "a3", "a forgotten id is never reused: {v}");

    // prune: two gone agents, one still holding a task (kept).
    p.ok(None, &["agent", "register", "--name", "old-1"]);
    p.ok(None, &["agent", "register", "--name", "old-2"]);
    p.ok(None, &["task", "add", "--title", "y", "--paths", "lib/**"]);
    p.ok(Some("old-2"), &["task", "next"]);
    for who in ["old-1", "old-2"] {
        p.ok(None, &["agent", "stop", who]);
    }
    // old-2's task went back to the queue on stop; claim it again as old-2
    // to model a gone agent that still holds one.
    p.ok(Some("old-2"), &["task", "next"]);
    let v = p.json(None, &["--json", "agent", "prune"]);
    let names = |k: &str| -> Vec<String> {
        v[k].as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names("forgotten"), ["old-1"], "{v}");
    assert_eq!(names("skipped"), ["old-2"], "{v}");
    let why = v["skipped"][0]["reason"].as_str().unwrap();
    assert!(why.contains("still holds task"), "{why}");
}

#[test]
fn hide_all_hides_every_visible_worker_but_never_the_lead() {
    let p = team();
    let w2 = p.json(
        None,
        &[
            "--json",
            "agent",
            "add",
            "--name",
            "worker-2",
            "--harness",
            "pi",
        ],
    )["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    p.ok(None, &["agent", "hide", "worker-2"]);
    let v = p.json(None, &["--json", "agent", "hide", "--all"]);
    let hidden: Vec<&str> = v["hidden"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(hidden, ["worker-1"], "already hidden worker-2 skipped: {v}");
    for pane in ["p2", w2.as_str()] {
        let tab = p.fake.tab_of(pane).unwrap();
        assert_eq!(p.fake.tab_label(&tab).as_deref(), Some("hidden"), "{pane}");
    }
    let lead_tab = p.fake.tab_of("p1").unwrap();
    assert_eq!(p.fake.tab_label(&lead_tab).as_deref(), Some("team"));
    // Nothing left to hide; neither an agent nor --all refuses.
    let v = p.json(None, &["--json", "agent", "hide", "--all"]);
    assert_eq!(v["hidden"], json!([]));
    assert!(!p.run(None, &["agent", "hide"]).status.success());
    // show --all mirrors it.
    p.ok(None, &["agent", "show", "--all"]);
    for pane in ["p2", w2.as_str()] {
        let tab = p.fake.tab_of(pane).unwrap();
        assert_eq!(p.fake.tab_label(&tab).as_deref(), Some("team"), "{pane}");
    }
}

#[test]
fn restart_idle_and_all_keep_tasks_and_leave_the_lead() {
    let p = team();
    p.ok(
        None,
        &["agent", "register", "--name", "worker-2", "--pane", "p3"],
    );
    // worker-1 works on t1 (holds its lease); worker-2 is idle.
    p.ok(None, &["task", "add", "--title", "x", "--paths", "src/**"]);
    p.ok(Some("worker-1"), &["task", "next"]);
    let splits = p.fake.calls("pane.split").len();

    // Dry run: worker-2 only; the lead and working worker-1 are kept; nothing changes.
    let v = p.json(None, &["--json", "agent", "restart", "--idle", "--dry-run"]);
    let names = |v: &Value| -> Vec<String> {
        v["restart"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names(&v), ["worker-2"], "{v}");
    assert_eq!(v["changes"], true);
    let skip = v["skip"].to_string();
    assert!(skip.contains("lead") && skip.contains("worker-1"), "{skip}");
    let v = p.json(None, &["--json", "agent", "restart", "--all", "--dry-run"]);
    assert_eq!(names(&v), ["worker-1", "worker-2"], "{v}");
    assert_eq!(v["working"], 1);
    assert!(
        v["lines"].to_string().contains("loses its current context"),
        "{v}"
    );
    assert_eq!(p.fake.calls("pane.split").len(), splits, "dry run spawned");
    assert!(p.fake.calls("pane.close").is_empty());

    // --idle: worker-2 gets a new pane, same id.
    let v = p.json(None, &["--json", "agent", "restart", "--idle"]);
    assert_eq!(v["restarted"], json!(["worker-2"]), "{v}");
    assert_eq!(p.fake.calls("pane.split").len(), splits + 1);
    let closed = |pane: &str| {
        p.fake
            .calls("pane.close")
            .iter()
            .any(|c| c["params"]["pane_id"] == pane)
    };
    assert!(closed("p3") && !closed("p2") && !closed("p1"));
    assert!(!pane_of(&p, "worker-2").is_empty());

    // --all: working worker-1 restarts too, keeps t1 and its lease, gets ▶ resume.
    let v = p.json(None, &["--json", "agent", "restart", "--all"]);
    assert_eq!(v["restarted"], json!(["worker-1", "worker-2"]), "{v}");
    let t = p.json(None, &["task", "get", "t1", "--json"]);
    assert_eq!(t["assignee"], "worker-1");
    let leases = p.json(None, &["lease", "list", "--json"]).to_string();
    assert!(leases.contains("src/**"), "{leases}");
    assert!(p.inbox("worker-1").contains("▶ resume worker-1"));
    // The lead was never touched; --include-lead adds it.
    assert!(closed("p2") && !closed("p1"));
    assert_eq!(pane_of(&p, "lead"), "p1");
    let v = p.json(
        None,
        &[
            "--json",
            "agent",
            "restart",
            "--idle",
            "--include-lead",
            "--dry-run",
        ],
    );
    assert!(names(&v).contains(&"lead".to_string()), "{v}");
}

#[test]
fn restart_idle_leaves_gone_agents_unless_gone_is_given() {
    let p = team();
    p.ok(
        None,
        &["agent", "register", "--name", "worker-2", "--pane", "p3"],
    );
    p.ok(None, &["agent", "stop", "worker-2"]);
    let names = |v: &Value| -> Vec<String> {
        v["restart"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap().to_string())
            .collect()
    };

    // --idle and --all: live agents only; the gone one is kept and says why.
    for flag in ["--idle", "--all"] {
        let v = p.json(None, &["--json", "agent", "restart", flag, "--dry-run"]);
        assert_eq!(names(&v), ["worker-1"], "{flag}: {v}");
        let lines = v["lines"].to_string();
        assert!(lines.contains("worker-2: gone (--gone)"), "{lines}");
    }
    // --gone alone: only the gone one. With --idle: both.
    let v = p.json(None, &["--json", "agent", "restart", "--gone", "--dry-run"]);
    assert_eq!(names(&v), ["worker-2"], "{v}");
    assert!(v["lines"].to_string().contains("worker-2 (gone)"), "{v}");
    let v = p.json(
        None,
        &[
            "--json",
            "agent",
            "restart",
            "--idle",
            "--gone",
            "--dry-run",
        ],
    );
    assert_eq!(names(&v), ["worker-1", "worker-2"], "{v}");

    // A real --idle run does not bring worker-2 back.
    let splits = p.fake.calls("pane.split").len();
    let v = p.json(None, &["--json", "agent", "restart", "--idle"]);
    assert_eq!(v["restarted"], json!(["worker-1"]), "{v}");
    assert_eq!(p.fake.calls("pane.split").len(), splits + 1);
    let list = p.json(None, &["--json", "agent", "list"]);
    let w2 = list
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "worker-2")
        .unwrap();
    assert_eq!(w2["status"], "gone", "{list}");

    // --gone brings it back.
    let v = p.json(None, &["--json", "agent", "restart", "--gone"]);
    assert_eq!(v["restarted"], json!(["worker-2"]), "{v}");
    assert!(!pane_of(&p, "worker-2").is_empty());
}

fn pane_of(p: &Proj, name: &str) -> String {
    let v = p.json(None, &["--json", "agent", "list"]);
    let a = v
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == name)
        .unwrap_or_else(|| panic!("{name} in {v}"));
    a["pane_id"].as_str().unwrap_or_default().to_string()
}

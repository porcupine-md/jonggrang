//! End to end, once per available harness (`jg_hook::harness::KINDS`):
//! `jonggrang init --agents <kind> --yes`, then `agent add --harness <kind>
//! --model … --effort high` against a fake candi session, with a fake
//! `<kind>` binary on PATH. Checks the argv and env the agent is started
//! with (hook/tool launch args, model and effort), that the shared launch
//! files land in jonggrang's config dir, and that the project tree never
//! gets a harness file, except a ProjectLaunch harness's workspace files
//! (antigravity's `.agents/`), checked for our entries with the user's
//! kept. The wizard's detection sees every kind on PATH.
use jg_hook::harness::{self, Effort};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

/// A minimal candi: panes p0 (board) and p1 (lead) in tab t1; `pane.split`
/// adds one, `pane.move` keeps everything in t1. Every request is recorded.
struct Fake {
    requests: Arc<Mutex<Vec<Value>>>,
}

impl Fake {
    fn start(socket: &Path) -> Fake {
        let listener = UnixListener::bind(socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let panes = Arc::new(Mutex::new(vec!["p0".to_string(), "p1".to_string()]));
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
                let fixture = jg_runtime::fixtures::value;
                let reply = match req["method"].as_str().unwrap_or("") {
                    "agent.get" => {
                        json!({"id": req["id"], "error": {"code": "agent_not_found", "message": "no"}})
                    }
                    "pane.list" => {
                        let ps: Vec<Value> = panes
                            .lock()
                            .unwrap()
                            .iter()
                            .map(|id| json!({"pane_id": id, "tab_id": "t1", "workspace_id": "w1"}))
                            .collect();
                        json!({"id": req["id"], "result": {"panes": ps}})
                    }
                    "tab.list" => json!({"id": req["id"], "result": {"tabs": [
                        {"tab_id": "t1", "workspace_id": "w1", "label": "team"}
                    ]}}),
                    "pane.split" => {
                        let mut ps = panes.lock().unwrap();
                        let id = format!("p{}", ps.len());
                        ps.push(id.clone());
                        let mut r = fixture(jg_runtime::fixtures::PANE_SPLIT);
                        r["pane"]["pane_id"] = json!(id);
                        r["pane"]["tab_id"] = json!("t1");
                        json!({"id": req["id"], "result": r})
                    }
                    "pane.move" => {
                        let mut r = fixture(jg_runtime::fixtures::PANE_MOVE_TAB);
                        let m = &mut r["move_result"];
                        m["pane"]["pane_id"] = req["params"]["pane_id"].clone();
                        m["pane"]["tab_id"] = json!("t1");
                        m["closed_tab_id"] = Value::Null;
                        json!({"id": req["id"], "result": r})
                    }
                    _ => json!({"id": req["id"], "result": {"type": "ok"}}),
                };
                log.lock().unwrap().push(req);
                let mut out = stream;
                let _ = out.write_all(format!("{reply}\n").as_bytes());
            }
        });
        Fake { requests }
    }

    fn last(&self, method: &str) -> Value {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|r| r["method"] == method)
            .unwrap_or_else(|| panic!("no {method} call"))["params"]
            .clone()
    }
}

/// A project (`root`), a home with jonggrang's config dir (`home`), a
/// directory of fake harness binaries first on PATH (`bin`) and a fake
/// candi socket, each in its own temp dir so the project stays clean.
struct World {
    _dirs: Vec<tempfile::TempDir>,
    root: PathBuf,
    home: PathBuf,
    bin: PathBuf,
    fake: Fake,
}

fn canon_tmp() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = std::fs::canonicalize(d.path()).unwrap();
    (d, p)
}

impl World {
    fn new() -> World {
        let (d1, root) = canon_tmp();
        let (d2, home) = canon_tmp();
        let (d3, bin) = canon_tmp();
        let (d4, sock) = canon_tmp();
        let git = |args: &[&str]| {
            assert!(Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .output()
                .unwrap()
                .status
                .success());
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "T"]);
        let socket = sock.join("candi.sock");
        let fake = Fake::start(&socket);
        let w = World {
            _dirs: vec![d1, d2, d3, d4],
            root,
            home,
            bin,
            fake,
        };
        std::fs::write(w.bin.join(".socket"), socket.display().to_string()).unwrap();
        w
    }

    fn socket(&self) -> String {
        std::fs::read_to_string(self.bin.join(".socket")).unwrap()
    }

    /// Fake executables for every command name of `kinds` (they print a version).
    fn install_fakes(&self, kinds: &[&str]) {
        for k in kinds {
            for c in harness::get(k).unwrap().commands {
                let p = self.bin.join(c);
                jg_core::testexec::write_executable(
                    &p,
                    format!("#!/bin/sh\necho \"{c} 9.9.9 (fake)\"\n"),
                );
            }
        }
    }

    fn config_dir(&self) -> PathBuf {
        self.home.join(".config").join("jonggrang")
    }

    fn run(&self, args: &[&str]) -> Output {
        let path = format!(
            "{}:{}",
            self.bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        Command::new(BIN)
            .arg("--root")
            .arg(&self.root)
            .args(args)
            .current_dir(&self.root)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("PATH", path)
            .env("NO_COLOR", "1")
            .env("CANDI_SOCKET_PATH", self.socket())
            .env_remove("JG_AGENT")
            .env_remove("JG_ROLE")
            .env_remove("JG_KIND")
            .env_remove("CANDI_SESSION")
            .env_remove("CANDI_PANE_ID")
            .stdin(std::process::Stdio::null())
            .output()
            .expect("spawn jonggrang")
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(
            o.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    /// Files under the project but `.git/` and `.jonggrang/`, sorted.
    fn project_files(&self) -> Vec<String> {
        fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                let rel = p.strip_prefix(base).unwrap().display().to_string();
                if rel == ".git" || rel == ".jonggrang" {
                    continue;
                }
                if p.is_dir() {
                    walk(base, &p, out);
                } else {
                    out.push(rel);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &self.root, &mut out);
        out.sort();
        out
    }
}

/// Whether `needle` appears in `hay` as a contiguous run.
fn contains_run(hay: &[String], needle: &[String]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect()
}

/// The model and effort `agent add` gets for `kind`: a provider/model and
/// `high` when the harness takes both, else what it takes (checked against
/// the refusal `agent add` gives).
fn selection(w: &World, kind: &str) -> (Option<&'static str>, Option<Effort>) {
    let tries: [(Option<&str>, Option<Effort>); 4] = [
        (Some("prov/model-x"), Some(Effort::High)),
        (Some("prov/model-x"), None),
        (None, Some(Effort::High)),
        (None, None),
    ];
    for (m, e) in tries {
        if harness::model_launch(kind, &w.root, m, e).is_ok() {
            return (m, e);
        }
    }
    unreachable!("(None, None) always works")
}

fn e2e(kind: &str) {
    let w = World::new();
    w.install_fakes(&[kind]);
    let before = w.project_files();
    w.ok(&["up", "--no-start", "--agents", kind]);
    // init: the team file, .gitignore, nothing of the harness.
    let mut expect = before.clone();
    expect.extend([".gitignore".to_string(), "jonggrang.yaml".to_string()]);
    expect.sort();
    assert_eq!(
        w.project_files(),
        expect,
        "{kind}: init wrote harness files"
    );

    // A running team: board p0, lead p1; agents beside it in the team tab.
    let f = w.root.join("jonggrang.yaml");
    let yaml = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, format!("placement: pane\n{yaml}")).unwrap();
    std::fs::write(
        w.root.join(".jonggrang/runtime.json"),
        json!({"socket": w.socket(), "session": "s1", "workspace": "w1", "board_pane": "p0"})
            .to_string(),
    )
    .unwrap();
    w.ok(&[
        "agent", "register", "--name", "lead", "--role", "lead", "--pane", "p1",
    ]);

    // A refused model/effort is refused by `agent add` too, naming the harness.
    let (model, effort) = selection(&w, kind);
    if (model, effort) != (Some("prov/model-x"), Some(Effort::High)) {
        let o = w.run(&[
            "agent",
            "add",
            "--harness",
            kind,
            "--model",
            "prov/model-x",
            "--effort",
            "high",
        ]);
        assert!(
            !o.status.success(),
            "{kind}: model+effort should be refused"
        );
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains(kind), "{kind}: {err}");
    }
    // A harness that loads hooks and MCP only from its workspace writes
    // them there at launch: the user's own entries must survive it.
    let project_launch = harness::get(kind)
        .unwrap()
        .strategies
        .iter()
        .any(|s| matches!(s, harness::Strategy::ProjectLaunch(_)));
    if project_launch {
        seed_user_entries(&w);
    }
    let mut args = vec!["agent", "add", "--harness", kind, "--fresh"];
    if let Some(m) = model {
        args.extend(["--model", m]);
    }
    if let Some(e) = effort {
        args.extend(["--effort", e.as_str()]);
    }
    w.ok(&args);

    // What `agent add` itself wrote into the project (checked before
    // `launch_in` below rewrites the same files).
    if project_launch {
        let bin = std::fs::canonicalize(BIN).unwrap();
        check_project_launch(&w, kind, &bin);
        expect.extend(PROJECT_LAUNCH_FILES.iter().map(|f| f.to_string()));
        expect.sort();
    }
    assert_eq!(
        w.project_files(),
        expect,
        "{kind}: agent add wrote into the project"
    );

    let start = w.fake.last("agent.start");
    let split = w.fake.last("pane.split");
    assert_eq!(start["kind"], kind, "{start}");
    let argv = strings(&start["args"]);
    let env = &split["env"];

    // The hook/tool launch and the model args, as the registry computes them
    // for this binary and config dir.
    let bin = std::fs::canonicalize(BIN).unwrap();
    let launch = harness::launch_in(kind, &w.root, &bin, &w.config_dir()).unwrap();
    let m = harness::model_launch(kind, &w.root, model, effort).unwrap();
    for part in [&launch.args, &m.args] {
        assert!(
            contains_run(&argv, part),
            "{kind}: {part:?} not in {argv:?}"
        );
    }
    for (k, v) in launch.env.iter().chain(&m.env) {
        assert_eq!(
            env[k].as_str(),
            Some(v.as_str()),
            "{kind}: env {k} in {env}"
        );
    }
    // Permission flags for an unattended agent.
    let perm: Vec<String> = (harness::get(kind).unwrap().launch_args)(true)
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(
        contains_run(&argv, &perm),
        "{kind}: {perm:?} not in {argv:?}"
    );
    assert!(
        env["JG_AGENT"].as_str().is_some_and(|s| !s.is_empty()),
        "{env}"
    );

    // The startup trust prompt is answered for the project.
    if let Some(trust) = harness::get(kind).unwrap().trust_args {
        let t = trust(&w.root);
        assert!(contains_run(&argv, &t), "{kind}: {t:?} not in {argv:?}");
    }

    // Shared files went to the config dir (codex takes inline flags only);
    // a ProjectLaunch harness's go to exactly its workspace files.
    for f in &launch.files {
        let in_project = project_launch
            && PROJECT_LAUNCH_FILES
                .iter()
                .any(|p| f.as_path() == w.root.join(p));
        assert!(
            in_project
                || f.starts_with(w.config_dir().join("harness").join(kind))
                || f.starts_with(w.root.join(".jonggrang")),
            "{kind}: {}",
            f.display()
        );
    }
    // No other harness file in the project (agent add --save not given).
    assert_eq!(
        w.project_files(),
        expect,
        "{kind}: agent add wrote into the project"
    );
}

/// The workspace files a [`harness::Strategy::ProjectLaunch`] harness
/// (antigravity) writes at launch.
const PROJECT_LAUNCH_FILES: &[&str] = &[".agents/hooks.json", ".agents/mcp_config.json"];

/// The user's own `.agents/` entries, which a launch must keep.
fn seed_user_entries(w: &World) {
    let dir = w.root.join(".agents");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("hooks.json"),
        json!({"mine": {"enabled": true, "Stop": [{"type": "command", "command": "true"}]}})
            .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join("mcp_config.json"),
        json!({"mcpServers": {"user-srv": {"command": "user-mcp", "args": []}}}).to_string(),
    )
    .unwrap();
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The launch wrote our hook entry and the jonggrang MCP server into the
/// workspace files and kept the user's entries.
fn check_project_launch(w: &World, kind: &str, bin: &Path) {
    let hooks = read_json(&w.root.join(PROJECT_LAUNCH_FILES[0]));
    assert_eq!(
        hooks["mine"]["enabled"], true,
        "{kind}: user hook lost: {hooks}"
    );
    let ours = &hooks["jonggrang"];
    assert_eq!(ours["enabled"], true, "{kind}: {hooks}");
    let pre = ours["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap_or_else(|| panic!("{kind}: no PreToolUse hook: {hooks}"));
    assert!(
        pre.contains(&bin.display().to_string())
            && pre.ends_with(&format!("hook pre_tool --agent {kind}")),
        "{kind}: {pre}"
    );
    for event in ["SessionStart", "PostToolUse", "PreInvocation", "Stop"] {
        assert!(!ours[event].is_null(), "{kind}: no {event} hook: {hooks}");
    }

    let mcp = read_json(&w.root.join(PROJECT_LAUNCH_FILES[1]));
    let servers = &mcp["mcpServers"];
    assert_eq!(
        servers["user-srv"]["command"], "user-mcp",
        "{kind}: user server lost: {mcp}"
    );
    assert_eq!(
        servers["jonggrang"]["command"],
        bin.display().to_string(),
        "{kind}: {mcp}"
    );
    assert_eq!(
        servers["jonggrang"]["args"],
        json!(["mcp"]),
        "{kind}: {mcp}"
    );
}

macro_rules! e2e_tests {
    ($($name:ident: $kind:literal,)*) => {
        $(#[test] fn $name() { e2e($kind) })*

        /// Every available harness has an end-to-end test above.
        #[test]
        fn every_available_harness_has_an_e2e_test() {
            let mut covered = vec![$($kind),*];
            covered.sort();
            let mut kinds = harness::KINDS.to_vec();
            kinds.sort();
            assert_eq!(covered, kinds, "add an e2e_tests! line for each new harness");
        }
    };
}

e2e_tests! {
    e2e_claude: "claude",
    e2e_pi: "pi",
    e2e_codex: "codex",
    e2e_opencode: "opencode",
    e2e_gemini: "gemini",
    e2e_qwen: "qwen",
    e2e_copilot: "copilot",
    e2e_kimi: "kimi",
    e2e_omp: "omp",
    e2e_qodercli: "qodercli",
    e2e_crush: "crush",
    e2e_kilo: "kilo",
    e2e_antigravity: "antigravity",
}

/// The wizard's detection (and `harness list`) sees every available kind
/// whose binary is on PATH, under any of its command names.
#[test]
fn detection_lists_every_available_kind_on_path() {
    let w = World::new();
    w.install_fakes(harness::KINDS);
    let v: Value = serde_json::from_str(&w.ok(&["harness", "list", "--json"])).unwrap();
    for k in harness::KINDS {
        let row = v
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == *k)
            .unwrap_or_else(|| panic!("{k} missing from harness list"));
        assert_eq!(row["available"], true, "{row}");
        assert_eq!(row["installed"], true, "{row}");
        assert!(
            row["path"]
                .as_str()
                .unwrap()
                .starts_with(w.bin.to_str().unwrap()),
            "{row}"
        );
    }
}

//! Operator MCP planning tools: each runs its CLI command with `--json`,
//! the read-only split, the confirm actions, and ledger events in
//! `events_wait`.
use crate::operator::*;
use crate::ToolOut;
use jg_proto::Ledger;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

fn cfg(mode: Mode, projects: Vec<PathBuf>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: "scratch-op".into(),
        projects,
        sessions: vec![],
        candi_call: false,
        log_file: None,
        device: None,
        webhook: None,
        confirm_timeout: std::time::Duration::from_secs(120),
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn project(d: &Path, name: &str) -> PathBuf {
    let root = d.join(name);
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    jg_core::SqliteLedger::open(&root).unwrap();
    root
}

/// Records every CLI call; `branch list` answers two branch teams.
struct Cli {
    calls: RefCell<Vec<Vec<String>>>,
}

impl Cli {
    fn new() -> Cli {
        Cli {
            calls: RefCell::new(vec![]),
        }
    }

    fn run(&self, argv: &[String]) -> ToolOut {
        self.calls.borrow_mut().push(argv.to_vec());
        if argv.ends_with(&["branch".into(), "list".into(), "--json".into()]) {
            return Ok(json!([
                {"name": "feat-a", "branch": "feat/a", "path": "/r.clones/feat-a", "alive": true},
                {"name": "fix-b", "branch": "fix/b", "path": "/r.clones/fix-b", "alive": false}
            ])
            .to_string());
        }
        Ok(json!({"ok": true}).to_string())
    }

    /// The last call without its `--root <dir>` prefix.
    fn last(&self) -> Vec<String> {
        let c = self.calls.borrow().last().cloned().unwrap_or_default();
        match c.first().map(String::as_str) {
            Some("--root") => c[2..].to_vec(),
            _ => c,
        }
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn each_planning_tool_runs_its_cli_command_with_json() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    std::fs::write(p.join("plan.yaml"), "tasks: []\n").unwrap();
    let cli = Cli::new();
    let run = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::Full, vec![p.clone()]), &run);
    let plan = p.join("plan.yaml").display().to_string();
    let cases: Vec<(&str, Value, Vec<String>)> = vec![
        (
            "task_retry",
            json!({"task": "t3"}),
            s(&["task", "retry", "--json", "--", "t3"]),
        ),
        (
            "task_revert",
            json!({"task": "t3"}),
            s(&["task", "revert", "--yes", "--json", "--", "t3"]),
        ),
        (
            "task_revert",
            json!({"task": "t3", "dry_run": true}),
            s(&["task", "revert", "--yes", "--json", "--dry-run", "--", "t3"]),
        ),
        (
            "task_import",
            json!({"plan": "plan.yaml", "dry_run": true}),
            s(&["task", "import", "--json", "--dry-run", "--", &plan]),
        ),
        (
            "memory_search",
            json!({"query": "lease guard", "path": "src/**", "limit": 3}),
            s(&[
                "memory", "search", "--json", "--path", "src/**", "--limit", "3", "--", "lease",
                "guard",
            ]),
        ),
        (
            "memory_get",
            json!({"id": "01ABC"}),
            s(&["memory", "show", "--json", "--", "01ABC"]),
        ),
        ("team_get", json!({}), s(&["team", "show", "--json"])),
        (
            "team_get",
            json!({"global": true}),
            s(&["team", "show", "--json", "--global"]),
        ),
        (
            "team_set",
            json!({"lead": "claude:opus@max", "worker": ["pi", "codex"], "max_agents": 4}),
            s(&[
                "team",
                "set",
                "--json",
                "--lead",
                "claude:opus@max",
                "--worker",
                "pi",
                "--worker",
                "codex",
                "--max-agents",
                "4",
            ]),
        ),
        (
            "layout",
            json!({"tab": "agents", "preset": "grid", "save": true}),
            s(&["layout", "--json", "--save", "--", "agents", "grid"]),
        ),
        ("board_hide", json!({}), s(&["board", "--json", "hide"])),
        ("board_show", json!({}), s(&["board", "--json", "show"])),
        ("compact", json!({}), s(&["compact", "--json", "status"])),
        (
            "compact",
            json!({"action": "on"}),
            s(&["compact", "--json", "on"]),
        ),
        ("branch", json!({}), s(&["branch", "list", "--json"])),
        (
            "branch",
            json!({"action": "create", "name": "feat/c"}),
            s(&[
                "branch",
                "--json",
                "--no-interactive",
                "--session",
                "scratch-op",
                "--",
                "feat/c",
            ]),
        ),
        (
            "branch",
            json!({"action": "create", "name": "feat/c", "base": "develop"}),
            s(&[
                "branch",
                "--json",
                "--no-interactive",
                "--session",
                "scratch-op",
                "--base",
                "develop",
                "--",
                "feat/c",
            ]),
        ),
        (
            "branch",
            json!({"action": "close", "name": "feat-a", "push": false}),
            s(&[
                "branch",
                "close",
                "--yes",
                "--no-push",
                "--json",
                "--",
                "feat-a",
            ]),
        ),
        ("report", json!({}), s(&["report", "--json"])),
        (
            "report",
            json!({"since": "2h"}),
            s(&["report", "--json", "--since", "2h"]),
        ),
    ];
    for (tool, a, want) in cases {
        let out = op
            .call(tool, &args(a.clone()))
            .unwrap_or_else(|e| panic!("{tool} {a}: {e}"));
        assert_eq!(cli.last(), want, "{tool} {a}");
        // The CLI's --json document comes back unchanged.
        if cli.last() != s(&["branch", "list", "--json"]) {
            assert_eq!(out, json!({"ok": true}).to_string(), "{tool}");
        }
        assert_eq!(
            cli.calls.borrow().last().unwrap()[1],
            p.display().to_string()
        );
    }
    // branch show picks one row of `branch list` by branch or slug.
    let one: Value = serde_json::from_str(
        &op.call("branch", &args(json!({"action": "show", "name": "fix/b"})))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(one["name"], "fix-b");
    assert!(op
        .call("branch", &args(json!({"action": "show", "name": "nope"})))
        .unwrap_err()
        .contains("no branch team"));
}

#[test]
fn bad_arguments_are_refused_before_the_cli_runs() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let outside = d.path().join("plan.yaml");
    std::fs::write(&outside, "tasks: []\n").unwrap();
    let cli = Cli::new();
    let run = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::Full, vec![p.clone()]), &run);
    for (tool, a, want) in [
        (
            "task_import",
            json!({"plan": outside.display().to_string()}),
            "inside the project",
        ),
        (
            "task_import",
            json!({"plan": "../plan.yaml"}),
            "inside the project",
        ),
        (
            "task_import",
            json!({"plan": "missing.yaml"}),
            "no plan file",
        ),
        ("team_set", json!({}), "nothing to change"),
        ("memory_search", json!({}), "query and/or path"),
        (
            "compact",
            json!({"action": "sideways"}),
            "on, off or status",
        ),
        (
            "branch",
            json!({"action": "close", "name": "feat-a"}),
            "needs push",
        ),
        (
            "branch",
            json!({"action": "delete"}),
            "list, show, create or close",
        ),
        (
            "layout",
            json!({"tab": "reset", "preset": "grid"}),
            "layout_apply",
        ),
    ] {
        let e = op.call(tool, &args(a.clone())).unwrap_err();
        assert!(e.contains(want), "{tool} {a}: {e}");
    }
    assert!(cli.calls.borrow().is_empty(), "{:?}", cli.calls.borrow());
}

#[test]
fn read_only_lists_only_the_reading_planning_tools() {
    let ro: Vec<String> = list_tools(Mode::ReadOnly)
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for t in [
        "memory_search",
        "memory_get",
        "team_get",
        "report",
        "branch",
    ] {
        assert!(ro.contains(&t.to_string()), "{t}");
    }
    for t in [
        "task_retry",
        "task_revert",
        "task_import",
        "team_set",
        "layout",
        "board_hide",
        "board_show",
        "compact",
    ] {
        assert!(!ro.contains(&t.to_string()), "{t}");
        assert!(gate(Mode::ReadOnly, t, &Map::new()).is_err(), "{t}");
        assert!(gate(Mode::Control, t, &Map::new()).is_ok(), "{t}");
    }
    // branch: list and show only.
    assert!(gate(Mode::ReadOnly, "branch", &Map::new()).is_ok());
    assert!(gate(Mode::ReadOnly, "branch", &args(json!({"action": "show"}))).is_ok());
    for a in ["create", "close"] {
        let e = gate(Mode::ReadOnly, "branch", &args(json!({"action": a}))).unwrap_err();
        assert!(e.contains("read-only"), "{e}");
    }

    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let cli = Cli::new();
    let run = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![p.clone()]), &run);
    let e = op
        .call("team_set", &args(json!({"lead": "claude"})))
        .unwrap_err();
    assert!(e.contains("read-only"), "{e}");
    assert!(cli.calls.borrow().is_empty());
    assert!(op.call("team_get", &Map::new()).is_ok());
    assert!(op
        .call("memory_search", &args(json!({"query": "x"})))
        .is_ok());
}

#[test]
fn confirm_actions_wait_for_the_user_in_control_mode() {
    let a = Map::new();
    assert!(needs_confirm("task_revert", &args(json!({"task": "t1"}))));
    assert!(!needs_confirm(
        "task_revert",
        &args(json!({"task": "t1", "dry_run": true}))
    ));
    assert!(needs_confirm("team_set", &a));
    assert!(needs_confirm("branch", &args(json!({"action": "close"}))));
    for t in [
        "branch",
        "task_retry",
        "task_import",
        "team_get",
        "layout",
        "compact",
        "report",
    ] {
        assert!(!needs_confirm(t, &a), "{t}");
    }

    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let cli = Cli::new();
    let run = |a: &[String]| cli.run(a);
    let asked = RefCell::new(vec![]);
    let deny = |ask: &Ask| {
        asked.borrow_mut().push(ask.tool.clone());
        Verdict::Denied
    };
    let op = Operator::new(cfg(Mode::Control, vec![p.clone()]), &run).with_confirmer(&deny);
    for (tool, a) in [
        ("task_revert", json!({"task": "t1"})),
        ("team_set", json!({"reviewer": "none"})),
        (
            "branch",
            json!({"action": "close", "name": "feat-a", "push": true}),
        ),
    ] {
        let e = op.call(tool, &args(a)).unwrap_err();
        assert!(e.contains("denied"), "{tool}: {e}");
    }
    assert_eq!(*asked.borrow(), ["task_revert", "team_set", "branch"]);
    assert!(cli.calls.borrow().is_empty(), "nothing ran");
    // No confirm: runs at once.
    op.call("task_revert", &args(json!({"task": "t1", "dry_run": true})))
        .unwrap();
    op.call("task_retry", &args(json!({"task": "t1"}))).unwrap();
    assert_eq!(asked.borrow().len(), 3);

    // Allowed once: it runs.
    let allow = |_: &Ask| Verdict::Once;
    let op = Operator::new(cfg(Mode::Control, vec![p.clone()]), &run).with_confirmer(&allow);
    op.call("team_set", &args(json!({"reviewer": "none"})))
        .unwrap();
    assert_eq!(
        cli.last(),
        s(&["team", "set", "--json", "--reviewer", "none"])
    );
}

#[test]
fn events_wait_merges_the_ledgers_events_behind_one_cursor() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let cli = Cli::new();
    let run = |a: &[String]| cli.run(a);
    let candi = |m: &str, _: Value| -> Result<Value, String> {
        Ok(match m {
            "workspace.list" => json!({"workspaces": []}),
            "tab.list" => json!({"tabs": []}),
            "pane.list" => json!({"panes": []}),
            _ => json!({}),
        })
    };
    let op = Operator::new(cfg(Mode::Full, vec![p.clone()]), &run).with_candi(&candi);
    let proj = p.display().to_string();
    let wait = |a: Value| -> Value {
        serde_json::from_str(&op.call("events_wait", &args(a)).unwrap()).unwrap()
    };
    let cur = wait(json!({"timeout": 0, "project": proj}))["cursor"]
        .as_str()
        .unwrap()
        .to_string();
    let l = jg_core::SqliteLedger::open(&p).unwrap();
    l.emit(
        "lease.released",
        Some("t1"),
        Some("a2"),
        json!({"glob": "src/**"}),
    )
    .unwrap();
    l.emit("review.approved", Some("t1"), Some("a3"), json!({}))
        .unwrap();
    l.emit("link.sent", None, Some("a2"), json!({})).unwrap();
    // An operator action (the planning tool logs into the project).
    op.call("task_retry", &args(json!({"task": "t1"}))).unwrap();
    let got = wait(json!({"timeout": 0, "cursor": cur, "project": proj}));
    let kinds: Vec<&str> = got["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    // The first events_wait's own log entry is not reported; link.sent is
    // not a board kind.
    assert_eq!(
        kinds,
        ["lease.released", "review.approved", "operator.call"],
        "{got}"
    );
    assert_eq!(got["events"][2]["data"]["tool"], "task_retry");
    // Its own log entry does not wake the next wait.
    let next = got["cursor"].as_str().unwrap().to_string();
    let quiet = wait(json!({"timeout": 0, "cursor": next, "project": proj}));
    assert_eq!(quiet["events"], json!([]), "{quiet}");
}

// ---- t27: projects filter, ci./notify., events_history, gate_log, push ----

fn empty_candi(m: &str, _: Value) -> Result<Value, String> {
    Ok(match m {
        "workspace.list" => json!({"workspaces": []}),
        "tab.list" => json!({"tabs": []}),
        "pane.list" => json!({"panes": []}),
        _ => json!({}),
    })
}

fn kinds_of(v: &Value) -> Vec<String> {
    v["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn events_wait_filters_by_a_list_of_projects_and_forwards_ci_and_notify() {
    let d = tempfile::tempdir().unwrap();
    let (a, b, c) = (
        project(d.path(), "alpha"),
        project(d.path(), "beta"),
        project(d.path(), "gamma"),
    );
    let cli = Cli::new();
    let run = |x: &[String]| cli.run(x);
    let op = Operator::new(cfg(Mode::Full, vec![a.clone(), b.clone(), c.clone()]), &run)
        .with_candi(&empty_candi);
    let wait = |x: Value| -> Value {
        serde_json::from_str(&op.call("events_wait", &args(x)).unwrap()).unwrap()
    };
    let (pa, pb) = (a.display().to_string(), b.display().to_string());
    let filt = json!({"timeout": 0, "project": pa, "projects": [pb]});
    let cur = wait(filt.clone())["cursor"].as_str().unwrap().to_string();
    for (root, kind) in [
        (&a, "ci.run"),
        (&b, "notify.sent"),
        (&c, "task.added"),
        (&a, "link.sent"),
    ] {
        jg_core::SqliteLedger::open(root)
            .unwrap()
            .emit(kind, None, Some("a2"), json!({}))
            .unwrap();
    }
    let mut next = filt;
    next["cursor"] = json!(cur);
    let got = wait(next);
    let mut kinds = kinds_of(&got);
    kinds.sort();
    // gamma is filtered out; link.sent is not a board kind.
    assert_eq!(kinds, ["ci.run", "notify.sent"], "{got}");
    // An unknown project in the list is refused like project.
    let err = op
        .call(
            "events_wait",
            &args(json!({"timeout": 0, "projects": ["/nope/none"]})),
        )
        .unwrap_err();
    assert!(err.contains("no project"), "{err}");
}

#[test]
fn events_history_returns_the_last_events_oldest_first() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let log = d.path().join("host/events.jsonl");
    crate::operator_events::set_host_log(Some(log.clone()));
    let cli = Cli::new();
    let run = |x: &[String]| cli.run(x);
    let op = Operator::new(cfg(Mode::Full, vec![p.clone()]), &run).with_candi(&empty_candi);
    let l = jg_core::SqliteLedger::open(&p).unwrap();
    for k in ["task.added", "link.sent", "task.claimed", "ci.run"] {
        l.emit(k, Some("t1"), Some("a2"), json!({})).unwrap();
    }
    // events_wait's own operator.call entry is left out.
    op.call(
        "events_wait",
        &args(json!({"timeout": 0, "project": p.display().to_string()})),
    )
    .unwrap();
    crate::operator_events::host_emit(
        &log,
        "notify",
        json!({"title": "hi", "scope": {"projects": [p.display().to_string()]}}),
    );
    let hist = |x: Value| -> Value {
        serde_json::from_str(&op.call("events_history", &args(x)).unwrap()).unwrap()
    };
    let all = hist(json!({}));
    assert_eq!(
        kinds_of(&all),
        ["task.added", "task.claimed", "ci.run", "host.notify"],
        "{all}"
    );
    assert!(all["events"][3].get("scope").is_none(), "{all}");
    let two = hist(json!({"n": 2, "kinds": ["task"]}));
    assert_eq!(kinds_of(&two), ["task.added", "task.claimed"], "{two}");
    let last = hist(json!({"n": 1}));
    assert_eq!(kinds_of(&last), ["host.notify"], "{last}");
    // events_history's own calls do not show up either.
    assert_eq!(
        kinds_of(&hist(json!({"kinds": ["operator"]}))),
        Vec::<String>::new()
    );
    assert!(op
        .call("events_history", &args(json!({"n": 0})))
        .unwrap_err()
        .contains("positive"));
    crate::operator_events::set_host_log(None);
}

#[test]
fn gate_log_returns_the_redacted_tail_of_the_newest_log() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let cli = Cli::new();
    let run = |x: &[String]| cli.run(x);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![p.clone()]), &run).with_candi(&empty_candi);
    let missing = op
        .call("gate_log", &args(json!({"task": "t1"})))
        .unwrap_err();
    assert!(missing.contains("no gate log for task t1"), "{missing}");
    let secret = "hunter2hunter2";
    let body = format!("line one\nline two\ndb postgres://app:{secret}@db/x\nfinal line\n");
    jg_core::gate::summary::save_log(&p, "t1", "$ cargo test\n", body.as_bytes()).unwrap();
    let v: Value =
        serde_json::from_str(&op.call("gate_log", &args(json!({"task": "t1"}))).unwrap()).unwrap();
    assert_eq!(v["task"], "t1");
    assert!(
        v["path"].as_str().unwrap().starts_with(".jonggrang/gates/"),
        "{v}"
    );
    assert_eq!(v["truncated"], false);
    let text = v["text"].as_str().unwrap();
    assert!(
        text.contains("line one") && text.contains("final line"),
        "{v}"
    );
    assert!(!text.contains(secret), "{v}");
    let tail: Value = serde_json::from_str(
        &op.call("gate_log", &args(json!({"task": "t1", "max_bytes": 15})))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(tail["truncated"], true);
    assert_eq!(tail["text"], "final line\n", "{tail}");
}

#[test]
fn gate_log_falls_back_to_the_ledger_without_a_log_file() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let cli = Cli::new();
    let run = |x: &[String]| cli.run(x);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![p.clone()]), &run).with_candi(&empty_candi);
    // A gate run elsewhere (or a cleaned log dir): only the ledger has it.
    let kept = jg_core::gate::output::GateOutput {
        at: 1798786100,
        passed: false,
        run: "isolated".into(),
        exit: "exit code 101".into(),
        bytes: 90000,
        truncated: true,
        text: "test a ... ok\ntest b ... FAILED\n".into(),
    };
    jg_core::SqliteLedger::open(&p)
        .unwrap()
        .set_meta(
            &jg_core::gate::output::key("t7"),
            &serde_json::to_string(&kept).unwrap(),
        )
        .unwrap();
    let v: Value =
        serde_json::from_str(&op.call("gate_log", &args(json!({"task": "t7"}))).unwrap()).unwrap();
    assert_eq!(v["source"], "ledger", "{v}");
    assert_eq!(v["path"], Value::Null, "{v}");
    assert_eq!(
        (v["run"].as_str(), v["exit"].as_str()),
        (Some("isolated"), Some("exit code 101"))
    );
    assert_eq!(v["passed"], false);
    assert_eq!(v["truncated"], true);
    assert!(v["text"].as_str().unwrap().ends_with("FAILED\n"), "{v}");
    let short: Value = serde_json::from_str(
        &op.call("gate_log", &args(json!({"task": "t7", "max_bytes": 20})))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(short["text"], "test b ... FAILED\n", "{short}");
    // A log file wins over the ledger.
    jg_core::gate::summary::save_log(&p, "t7", "", b"from the file\n").unwrap();
    let f: Value =
        serde_json::from_str(&op.call("gate_log", &args(json!({"task": "t7"}))).unwrap()).unwrap();
    assert_eq!(
        (f["source"].as_str(), f["text"].as_str()),
        (Some("log"), Some("from the file\n"))
    );
}

#[test]
fn events_subscribe_needs_the_opt_in_and_pushes_notifications() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let cli = Cli::new();
    let run = |x: &[String]| cli.run(x);
    let init = |caps: Value| {
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
               "params": {"protocolVersion": "2025-06-18", "capabilities": caps,
                          "clientInfo": {"name": "t", "version": "0"}}})
        .to_string()
    };
    let lines = |out: &[u8]| -> Vec<Value> {
        String::from_utf8_lossy(out)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    let proj = p.display().to_string();
    let sub = json!({"jsonrpc": "2.0", "id": 2, "method": "events/subscribe",
                     "params": {"subscription": "board", "project": proj, "kinds": ["lease"]}})
    .to_string();

    // Without the opt-in: no capability, subscribe is a JSON-RPC error.
    let op = Operator::new(cfg(Mode::Full, vec![p.clone()]), &run).with_candi(&empty_candi);
    let input = format!("{}\n{sub}\n", init(json!({})));
    let mut out = vec![];
    op.serve(&mut input.as_bytes(), &mut out).unwrap();
    let r = lines(&out);
    assert!(
        r[0]["result"]["capabilities"].get("experimental").is_none(),
        "{}",
        r[0]
    );
    assert_eq!(r[1]["error"]["code"], crate::METHOD_NOT_FOUND, "{}", r[1]);

    // With it: the reply advertises push; events come as notifications
    // while the client is quiet.
    let mut op = Operator::new(cfg(Mode::Full, vec![p.clone()]), &run).with_candi(&empty_candi);
    op.poll = std::time::Duration::from_millis(10);
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let root = p.clone();
    let first = init(json!({"experimental": {"jonggrang/events": {}}}));
    let feeder = std::thread::spawn(move || {
        let pace = std::time::Duration::from_millis(150);
        tx.send(first).unwrap();
        tx.send(sub.clone()).unwrap();
        // A duplicate id is refused.
        tx.send(sub).unwrap();
        std::thread::sleep(pace);
        let l = jg_core::SqliteLedger::open(&root).unwrap();
        l.emit("task.added", Some("t9"), None, json!({})).unwrap();
        l.emit(
            "lease.released",
            Some("t9"),
            Some("a2"),
            json!({"glob": "x/**"}),
        )
        .unwrap();
        std::thread::sleep(pace * 2);
        let unsub = json!({"jsonrpc": "2.0", "id": 4, "method": "events/unsubscribe",
                           "params": {"subscription": "board"}});
        tx.send(unsub.to_string()).unwrap();
        let again = json!({"jsonrpc": "2.0", "id": 5, "method": "events/unsubscribe",
                           "params": {"subscription": "board"}});
        tx.send(again.to_string()).unwrap();
    });
    let mut out = vec![];
    op.serve_channel(&rx, &mut out).unwrap();
    feeder.join().unwrap();
    let r = lines(&out);
    assert_eq!(
        r[0]["result"]["capabilities"]["experimental"]["jonggrang/events"]["push"], true,
        "{}",
        r[0]
    );
    assert_eq!(r[1]["result"]["subscription"], "board", "{}", r[1]);
    assert!(r[1]["result"]["cursor"].as_str().unwrap().starts_with('c'));
    assert_eq!(r[2]["error"]["code"], crate::INVALID_PARAMS, "{}", r[2]);
    let method = crate::operator_events::EVENTS_NOTIFICATION;
    let notes: Vec<&Value> = r.iter().filter(|m| m["method"] == method).collect();
    assert_eq!(notes.len(), 1, "{r:?}");
    let n = &notes[0]["params"];
    assert_eq!(n["subscription"], "board");
    assert_eq!(kinds_of(n), ["lease.released"], "{n}");
    // The notification's cursor works for events_wait.
    let cur = n["cursor"].as_str().unwrap();
    let w: Value = serde_json::from_str(
        &op.call("events_wait", &args(json!({"timeout": 0, "cursor": cur})))
            .unwrap(),
    )
    .unwrap();
    assert!(w.get("reset").is_none(), "{w}");
    let replies: Vec<&Value> = r.iter().filter(|m| m.get("id").is_some()).collect();
    let last = replies.len() - 1;
    assert_eq!(replies[last - 1]["result"], json!({}), "{r:?}");
    assert_eq!(
        replies[last]["error"]["code"],
        crate::INVALID_PARAMS,
        "{r:?}"
    );
}

#[test]
fn team_get_always_shows_team_ask() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    // `team show` leaves the default `ask:` block out; one that sets it keeps it.
    let default = json!({"path": "/x/jonggrang.yaml", "scope": "project", "exists": true,
                         "team": {"agents": [], "max_agents": 6}, "answers": {}});
    let off = json!({"team": {"ask": {"allow_jonggrang_tools": false}}});
    for (doc, want) in [(default, true), (off, false)] {
        let out = doc.to_string();
        let run = |_: &[String]| -> ToolOut { Ok(out.clone()) };
        let op = Operator::new(cfg(Mode::ReadOnly, vec![p.clone()]), &run);
        let v: Value = serde_json::from_str(&op.call("team_get", &Map::new()).unwrap()).unwrap();
        assert_eq!(v["team"]["ask"]["allow_jonggrang_tools"], want, "{v}");
    }
    // Output without a team object passes through untouched.
    let run = |_: &[String]| -> ToolOut { Ok("not json".into()) };
    let op = Operator::new(cfg(Mode::ReadOnly, vec![p.clone()]), &run);
    assert_eq!(op.call("team_get", &Map::new()).unwrap(), "not json");
}

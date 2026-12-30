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

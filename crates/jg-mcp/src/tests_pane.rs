//! Tests for `tools_pane.rs`: each tool becomes one `jonggrang pane …`
//! argv (the CLI checks space and rights; see jg-cli `pane.rs`). Only the
//! argv is checked here: `JONGGRANG_BIN` is process-global and belongs to
//! `tests_agent.rs`.
use crate::tools_pane::argv;
use serde_json::{json, Map, Value};

/// Tool names `tools_pane::defs()` lists, in order.
pub(crate) const TOOLS: &[&str] = &[
    "pane_list",
    "pane_read",
    "pane_wait_output",
    "pane_send",
    "pane_keys",
    "agent_prompt",
    "pane_split",
    "pane_close",
    "pane_move",
    "pane_focus",
    "pane_run",
    "tab_create",
    "tab_close",
    "tab_rename",
];

#[test]
fn defs_match_tools() {
    let names: Vec<String> = crate::tools_pane::defs()
        .iter()
        .map(|d| d["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(names, TOOLS);
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn ok(name: &str, v: Value) -> String {
    argv(name, &args(v))
        .expect("ours")
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .join(" ")
}

fn err(name: &str, v: Value) -> String {
    argv(name, &args(v)).expect("ours").unwrap_err()
}

#[test]
fn tools_become_pane_commands() {
    assert_eq!(ok("pane_list", json!({})), "pane list --json");
    assert_eq!(
        ok(
            "pane_read",
            json!({"agent": "worker-1", "lines": 20, "scrollback": true})
        ),
        "pane read --json --scrollback --lines=20 -- worker-1"
    );
    assert_eq!(
        ok(
            "pane_wait_output",
            json!({"pane": "w1:p2", "regex": "ok$", "timeout": 5})
        ),
        "pane wait --json --regex --timeout=5 -- w1:p2 ok$"
    );
    // Text that looks like a flag stays text.
    assert_eq!(
        ok(
            "pane_send",
            json!({"pane": "w1:p2", "text": "-rf", "enter": false})
        ),
        "pane send --json --no-enter -- w1:p2 -rf"
    );
    assert_eq!(
        ok(
            "pane_keys",
            json!({"agent": "worker-1", "keys": ["esc", "ctrl+c"]})
        ),
        "pane keys --json -- worker-1 esc ctrl+c"
    );
    assert_eq!(
        ok(
            "agent_prompt",
            json!({"agent": "worker-1", "text": "go", "wait": 0})
        ),
        "pane prompt --json --wait=0 -- worker-1 go"
    );
    assert_eq!(
        ok("pane_split", json!({"pane": "w1:p2", "direction": "down"})),
        "pane split --json --down -- w1:p2"
    );
    assert_eq!(
        ok("pane_close", json!({"pane": "w1:p4", "force": true})),
        "pane close --json --force -- w1:p4"
    );
    assert_eq!(
        ok("pane_move", json!({"agent": "worker-1", "tab": "hidden"})),
        "pane move --json -- worker-1 hidden"
    );
    assert_eq!(
        ok("pane_focus", json!({"pane": "w1:p1"})),
        "pane focus --json -- w1:p1"
    );
    assert_eq!(
        ok("pane_run", json!({"command": "cargo test", "tab": "tests"})),
        "pane run --json --tab=tests -- cargo test"
    );
    assert_eq!(
        ok("tab_create", json!({"label": "x"})),
        "pane tab-create --json -- x"
    );
    assert_eq!(
        ok("tab_close", json!({"tab": "x", "force": true})),
        "pane tab-close --json --force -- x"
    );
    assert_eq!(
        ok("tab_rename", json!({"tab": "x", "label": "y"})),
        "pane tab-rename --json -- x y"
    );
    assert!(argv("task_next", &Map::new()).is_none());
}

#[test]
fn bad_arguments_are_refused_before_running_anything() {
    for (name, v, want) in [
        ("pane_read", json!({}), "pass pane"),
        ("pane_read", json!({"pane": "a", "agent": "b"}), "not both"),
        ("pane_wait_output", json!({"pane": "a"}), "match or regex"),
        (
            "pane_wait_output",
            json!({"pane": "a", "match": "x", "regex": "y"}),
            "match or regex",
        ),
        ("pane_send", json!({"pane": "a"}), "text"),
        (
            "pane_keys",
            json!({"pane": "a", "keys": []}),
            "at least one key",
        ),
        (
            "pane_split",
            json!({"pane": "a", "direction": "left"}),
            "right or down",
        ),
        (
            "pane_close",
            json!({"pane": "a", "force": "yes"}),
            "true or false",
        ),
        (
            "agent_prompt",
            json!({"agent": "a", "text": "x", "wait": -1}),
            "integer",
        ),
    ] {
        let e = err(name, v);
        assert!(e.contains(want), "{name}: {e}");
    }
}

/// The tool runs as the caller (`JG_AGENT` = its id), whatever the server's
/// own environment says; no caller, no run.
#[test]
fn tools_run_as_the_caller() {
    use crate::tests::{call, ident, FakeInbox, FakeLedger};
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let (t, err) = call(
        "pane_send",
        json!({"agent": "worker-2", "text": "hi"}),
        &ident(Some("worker-1"), Some(jg_proto::Role::Worker)),
        &l,
        &i,
    );
    assert!(!err, "{t}");
    assert_eq!(
        t,
        "JG_AGENT=worker-1 jonggrang pane send --json -- worker-2 hi"
    );
    let (t, err) = call("pane_list", json!({}), &ident(None, None), &l, &i);
    assert!(err);
    assert!(t.starts_with("JG_AGENT not set"), "{t}");
}

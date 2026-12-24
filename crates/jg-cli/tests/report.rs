//! `jonggrang report` against a temp project whose ledger holds a scripted
//! session: text, JSON shape, the default window (last `up`) and HTML.
use jg_core::SqliteLedger;
use jg_proto::{Ledger, NewTask, TaskStatus};
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join(".config"))
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .env_remove("HERDR_SOCKET_PATH")
        .output()
        .expect("spawn jonggrang")
}

fn ok(root: &Path, args: &[&str]) -> String {
    let o = run(root, args);
    assert!(
        o.status.success(),
        "jonggrang {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

const EVIL: &str = "Fix <script>alert(\"x\")</script> & 'quote'";

/// A project with an old session (task `old`) and, after an `up`, tasks
/// `alpha` (gate failed, still in review), `beta` (waited, handed off,
/// rejected once, then approved) and `gamma` (EVIL title, no activity but
/// its `task.added`).
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    ok(root, &["up", "--no-start"]);
    let l = SqliteLedger::open(root).unwrap();
    let add = |id: &str, title: &str| {
        let t: NewTask = serde_json::from_value(json!({"id": id, "title": title})).unwrap();
        l.add_task(t).unwrap();
    };
    let emit = |kind: &str, task: Option<&str>, agent: Option<&str>, data: Value| {
        l.emit(kind, task, agent, data).unwrap();
    };
    add("old", "Old work");
    emit("agent.started", None, Some("w1"), json!({}));
    emit("task.claimed", Some("old"), Some("w1"), json!({}));
    emit(
        "task.done",
        Some("old"),
        Some("w1"),
        json!({"commit": "0ld0ld0ld"}),
    );
    // The session: a fresh `up`, minutes later in event time does not
    // matter; seq order does. Two starts in one burst.
    emit("agent.started", None, Some("lead"), json!({}));
    emit("agent.started", None, Some("w1"), json!({}));
    add("alpha", "Alpha task");
    add("beta", "Beta task");
    add("gamma", EVIL);
    emit("task.claimed", Some("alpha"), Some("w1"), json!({}));
    emit(
        "task.review",
        Some("alpha"),
        Some("w1"),
        json!({"gate": "failed"}),
    );
    emit("task.claimed", Some("beta"), Some("w2"), json!({}));
    emit(
        "task.waiting",
        Some("beta"),
        Some("w2"),
        json!({"on": "alpha", "reason": "needs alpha's api"}),
    );
    emit(
        "task.resumed",
        Some("beta"),
        Some("w2"),
        json!({"why": "alpha is done"}),
    );
    emit(
        "task.handed",
        Some("beta"),
        Some("w2"),
        json!({"to": "w3", "note": "out of time"}),
    );
    emit("task.claimed", Some("beta"), Some("w3"), json!({}));
    emit(
        "task.approval",
        Some("beta"),
        Some("w3"),
        json!({"commit": "beefcafe1234"}),
    );
    emit(
        "task.rejected",
        Some("beta"),
        Some("w3"),
        json!({"rejected_by": "rv", "reason": "missing <tests>"}),
    );
    emit("task.claimed", Some("beta"), Some("w3"), json!({}));
    emit(
        "task.approval",
        Some("beta"),
        Some("w3"),
        json!({"commit": "beefcafe5678"}),
    );
    emit(
        "task.done",
        Some("beta"),
        Some("w3"),
        json!({"commit": "beefcafe5678", "approved_by": "rv"}),
    );
    // alpha's note holds the failing gate's output (as finish_with leaves it).
    let note = (1..=20)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\nerror: test report_x failed";
    l.set_status("alpha", TaskStatus::Review, Some(&note))
        .unwrap();
    d
}

#[test]
fn report_json_shape_and_default_window() {
    let d = project();
    let v: Value = serde_json::from_str(&ok(d.path(), &["report", "--json"])).unwrap();
    assert!(v["session"]["window"]["since_up_seq"].is_i64(), "{v}");
    let ids: Vec<&str> = v["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["alpha", "beta", "gamma"],
        "the old session is out of the window"
    );

    let alpha = &v["tasks"][0];
    assert_eq!(alpha["status"], "review");
    assert_eq!(
        (alpha["gate_runs"].as_u64(), alpha["gate_failures"].as_u64()),
        (Some(1), Some(1))
    );
    let tail = alpha["failure_tail"].as_str().unwrap();
    assert!(
        tail.ends_with("error: test report_x failed") && !tail.contains("line 1\n"),
        "{tail}"
    );

    let beta = &v["tasks"][1];
    // Status is the ledger's (the scripted events leave the row queued).
    assert_eq!(beta["status"], "queued");
    assert_eq!(beta["assignees"], json!(["w2", "w3"]));
    assert_eq!(beta["commit"], "beefcafe5678");
    assert_eq!(beta["gate_runs"], 2);
    assert_eq!(beta["waits"][0]["detail"], "on alpha: needs alpha's api");
    assert_eq!(beta["handoffs"][0]["to"], "w3");
    assert_eq!(beta["rejections"][0]["reason"], "missing <tests>");
    assert!(beta["wall_secs"].is_i64());

    let agents: Vec<&str> = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(agents, ["w1", "w2", "w3"]);
    assert_eq!(v["agents"][2]["tasks_done"], 1);
    for k in [
        "tasks",
        "done",
        "gate_runs",
        "gate_failures",
        "waits",
        "handoffs",
        "rejections",
        "commits",
    ] {
        assert!(v["totals"][k].is_u64(), "totals.{k}");
    }
    assert_eq!(v["totals"]["tasks"], 3);
    assert_eq!(v["totals"]["gate_failures"], 1);

    let all: Value = serde_json::from_str(&ok(d.path(), &["report", "--all", "--json"])).unwrap();
    assert_eq!(all["tasks"][0]["id"], "old");
    assert_eq!(all["tasks"][0]["commit"], "0ld0ld0ld");
    let since: Value =
        serde_json::from_str(&ok(d.path(), &["report", "--since", "1d", "--json"])).unwrap();
    assert_eq!(since["tasks"].as_array().unwrap().len(), 4);
    assert!(!run(d.path(), &["report", "--since", "whenever"])
        .status
        .success());
}

#[test]
fn report_text_lists_tasks_agents_and_failures() {
    let d = project();
    let out = ok(d.path(), &["report"]);
    for want in [
        "Session report: since the last `jonggrang up`",
        "alpha",
        "Alpha task",
        "beta",
        "beefcafe",
        EVIL,
        "wait ",
        "handoff w2 → w3: out of time",
        "rejected by rv: missing <tests>",
        "failing gate (tail):",
        "error: test report_x failed",
        "AGENT",
        "Totals: 3 tasks",
    ] {
        assert!(out.contains(want), "missing {want:?} in:\n{out}");
    }
    assert!(!out.contains("Old work"), "{out}");
}

#[test]
fn report_html_has_every_task_and_escapes() {
    let d = project();
    let file = d.path().join("report.html");
    ok(
        d.path(),
        &["report", "--all", "--html", file.to_str().unwrap()],
    );
    let h = std::fs::read_to_string(&file).unwrap();
    assert!(h.starts_with("<!DOCTYPE html>"));
    for id in ["old", "alpha", "beta", "gamma"] {
        assert!(
            h.contains(&format!("<code>{id}</code>")),
            "task {id} missing"
        );
    }
    assert!(!h.contains("<script"), "titles must be escaped");
    assert!(
        h.contains("Fix &lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; &#39;quote&#39;")
    );
    assert!(h.contains("missing &lt;tests&gt;"));
    assert!(h.contains("prefers-color-scheme:dark"), "dark mode");
    assert!(h.contains("class=\"tl\""), "timeline bars");
    assert!(
        !h.contains("http://") && !h.contains("https://"),
        "no network"
    );
}

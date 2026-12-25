//! Tests for `stale.rs`: a server whose `jonggrang` binary was reinstalled.
use crate::stale::{live_exe, ExeWatch, STALE_WARNING};
use crate::tests::*;
use jg_proto::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[test]
fn deleted_suffix_resolves_to_the_new_file() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("jonggrang");
    std::fs::write(&exe, "new").unwrap();
    let deleted = PathBuf::from(format!("{} (deleted)", exe.display()));
    assert_eq!(live_exe(&deleted), Some(exe.clone()));
    assert_eq!(live_exe(&exe), Some(exe.clone()));
    std::fs::remove_file(&exe).unwrap();
    assert_eq!(live_exe(&deleted), None, "nothing at the path: fall back");
    assert_eq!(live_exe(&exe), None);
}

/// Replace `exe` the way an installer does: a new file renamed over it.
fn reinstall(exe: &Path) {
    let tmp = exe.with_extension("new");
    std::fs::write(&tmp, "binary v2, longer").unwrap();
    std::fs::rename(&tmp, exe).unwrap();
}

#[test]
fn watch_notices_a_replaced_binary() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("jonggrang");
    std::fs::write(&exe, "v1").unwrap();
    let w = ExeWatch::at(Some(exe.clone()), Duration::ZERO);
    assert!(!w.is_stale());
    std::fs::remove_file(&exe).unwrap();
    assert!(
        !w.is_stale(),
        "a missing file (install in progress) is not stale yet"
    );
    std::fs::write(&exe, "v1").unwrap();
    reinstall(&exe);
    assert!(w.is_stale());
    assert!(w.first_notice());
    assert!(!w.first_notice(), "notice only once");
    assert!(w.is_stale(), "stays stale");
}

#[test]
fn watch_is_throttled() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("jonggrang");
    std::fs::write(&exe, "v1").unwrap();
    let w = ExeWatch::at(Some(exe.clone()), Duration::from_secs(3600));
    assert!(!w.is_stale());
    reinstall(&exe);
    assert!(!w.is_stale(), "re-stat waits for the interval");
}

fn lead_agent() -> AgentInfo {
    AgentInfo {
        id: "lead".into(),
        name: "lead".into(),
        aliases: vec![],
        role: Role::Lead,
        kind: "claude".into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    }
}

/// Run `msgs` through a server watching `exe` (checked on every call).
fn run_watched(msgs: &[Value], exe: &Path, ledger: &FakeLedger, inbox: &FakeInbox) -> Vec<Value> {
    let input: String = msgs.iter().map(|m| format!("{m}\n")).collect();
    let mut inp = std::io::Cursor::new(input.into_bytes());
    let mut out = Vec::new();
    let watch = ExeWatch::at(Some(exe.to_path_buf()), Duration::ZERO);
    crate::serve_watched(
        &mut inp,
        &mut out,
        &worker(),
        ledger,
        inbox,
        None,
        None,
        watch,
    )
    .unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn text(v: &Value) -> (&str, bool) {
    let r = &v["result"];
    (
        r["content"][0]["text"].as_str().unwrap(),
        r["isError"].as_bool().unwrap(),
    )
}

#[test]
fn stale_server_warns_refuses_task_done_and_tells_the_lead_once() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("jonggrang");
    std::fs::write(&exe, "v1").unwrap();
    let l = running_for("worker-1");
    l.agents.borrow_mut().push(lead_agent());
    let i = FakeInbox::default();

    // Fresh: no warning, and task_current works normally.
    let out = run_watched(&[call_msg("task_current", json!({}))], &exe, &l, &i);
    let (t, err) = text(&out[0]);
    assert!(!err && !t.contains(STALE_WARNING), "{t}");

    // Reinstalled while serving: the first call after it is stale.
    let input = [
        call_msg("task_current", json!({})),
        call_msg("task_done", json!({})),
        call_msg("task_current", json!({})),
    ];
    let input: String = input.iter().map(|m| format!("{m}\n")).collect();
    let mut inp = std::io::Cursor::new(input.into_bytes());
    let mut out = Vec::new();
    let watch = ExeWatch::at(Some(exe.clone()), Duration::ZERO);
    reinstall(&exe);
    crate::serve_watched(&mut inp, &mut out, &worker(), &l, &i, None, None, watch).unwrap();
    let out: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|x| serde_json::from_str(x).unwrap())
        .collect();
    let (t, err) = text(&out[0]);
    assert!(!err && t.starts_with(STALE_WARNING), "{t}");
    assert!(t.contains("t1"), "the tool still ran: {t}");
    let (t, err) = text(&out[1]);
    assert!(err && t.starts_with(STALE_WARNING), "{t}");
    assert!(
        t.contains("task_done refused") && t.contains("allow_stale"),
        "{t}"
    );
    assert_eq!(
        l.get_task("t1").unwrap().status,
        TaskStatus::Running,
        "no gate, no commit"
    );
    let to_lead = i.unread("lead").unwrap();
    assert_eq!(to_lead.len(), 1, "lead told once: {to_lead:?}");
    assert_eq!(to_lead[0].from, "jonggrang");
    assert!(to_lead[0].body.contains("worker-1"), "{}", to_lead[0].body);
}

#[test]
fn allow_stale_runs_task_done_anyway() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("jonggrang");
    std::fs::write(&exe, "v1").unwrap();
    let l = running_for("worker-1");
    let i = FakeInbox::default();
    let input = format!("{}\n", call_msg("task_done", json!({"allow_stale": true})));
    let mut inp = std::io::Cursor::new(input.into_bytes());
    let mut out = Vec::new();
    let watch = ExeWatch::at(Some(exe.clone()), Duration::ZERO);
    reinstall(&exe);
    crate::serve_watched(&mut inp, &mut out, &worker(), &l, &i, None, None, watch).unwrap();
    let v: Value = serde_json::from_slice(out.split(|b| *b == b'\n').next().unwrap()).unwrap();
    let (t, err) = text(&v);
    assert!(
        !err && t.starts_with(STALE_WARNING) && t.contains("gate passed"),
        "{t}"
    );
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Done);
}

/// An executable shell script at `dir/name`.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// The lead's server outlived a reinstall that left nothing at its exe path
/// (an older server even spawned `…/jonggrang (deleted)` as is): the spawn
/// fails with ENOENT. The fallback runs instead; when that is missing too,
/// the error names both paths and says how to recover.
#[test]
fn a_missing_binary_falls_back_and_the_error_names_the_path() {
    let d = tempfile::tempdir().unwrap();
    let gone = PathBuf::from(format!(
        "{} (deleted)",
        d.path().join("jonggrang").display()
    ));
    let fallback = script(d.path(), "fallback", "echo ran \"$@\"");
    let out = crate::run_exe(&gone, Some(&fallback), &["agent", "add"], &[]).unwrap();
    assert_eq!(out, "ran agent add");

    let none = d.path().join("nope");
    let e = crate::run_exe(&gone, Some(&none), &["agent", "add"], &[]).unwrap_err();
    assert!(e.contains(&gone.display().to_string()), "{e}");
    assert!(e.contains(&none.display().to_string()), "{e}");
    assert!(e.contains("No such file or directory"), "{e}");
    assert!(e.contains("restart this agent's MCP server"), "{e}");
    let e = crate::run_exe(&gone, None, &["x"], &[]).unwrap_err();
    assert!(e.contains(&gone.display().to_string()), "{e}");
}

#[test]
fn run_exe_passes_args_and_agent_identity() {
    let d = tempfile::tempdir().unwrap();
    let p = script(d.path(), "who", "echo \"$JG_AGENT $1\"");
    let out = crate::run_exe(&p, None, &["hi"], &[("JG_AGENT", "a9")]).unwrap();
    assert_eq!(out, "a9 hi");
    let fail = script(d.path(), "fail", "echo nope >&2; exit 3");
    assert_eq!(
        crate::run_exe(&fail, None, &["x"], &[]).unwrap_err(),
        "nope"
    );
}

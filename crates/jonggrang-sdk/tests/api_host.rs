//! The typed API (`Operator::api`) against the real host daemon, whose
//! operator server follows the API spec (tests/common): at least one call
//! per group, the arguments as the host sees them, typed results decoded
//! from the spec's examples, and the mode refusals (read-only refuses write
//! tools; control gets the confirm denial when nobody answers).
#![cfg(unix)]

mod common;

use std::future::IntoFuture;
use std::time::Duration;

use common::{spec, spec_host, SpecHost};
use jg_tunnel::daemon::Answer;
use jg_tunnel::mode::Mode as HostMode;
use jonggrang_sdk::api::{BranchAction, Preset, TaskCancelArgs, TaskListArgs};
use jonggrang_sdk::{Client, DeviceKey, Error, Operator, Relays, Session};
use serde_json::json;

fn timeout<F: std::future::Future>(f: F) -> tokio::time::Timeout<F> {
    tokio::time::timeout(Duration::from_secs(20), f)
}

/// Pairs a new device as `mode` and opens an operator stream.
async fn operator(h: &SpecHost, mode: HostMode) -> (Session, Operator) {
    let mut offer = h.d.offer_pair(mode, None, Duration::from_secs(60));
    let code = offer.code.clone();
    let approver = tokio::spawn(async move {
        let a = offer.requests.recv().await.unwrap();
        a.answer(Answer::Approve);
    });
    let c = Client::new(DeviceKey::generate())
        .with_relays(Relays::Disabled)
        .with_bind_addr("127.0.0.1:0".parse().unwrap())
        .with_client_name("api-test");
    let ticket = h.d.ticket().encode().parse().unwrap();
    let m = c.pair(&ticket, &code, "api device").await.unwrap();
    approver.await.unwrap();
    let session = c.connect(&m).await.unwrap();
    let op = timeout(session.operator()).await.unwrap().unwrap();
    (session, op)
}

fn refusal(e: Error) -> String {
    match e {
        Error::Tool { message, .. } | Error::ModeTooLow(message) => message,
        other => panic!("not a tool refusal: {other:?}"),
    }
}

#[tokio::test]
async fn one_call_per_group_in_control_mode() {
    let h = spec_host(false).await;
    let (session, op) = operator(&h, HostMode::Control).await;
    let api = op.api();

    // projects
    let projects = timeout(api.projects_list().into_future())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(projects.projects[0].name, "app");
    assert!(projects.projects[0].running);
    let r = api.project_new("demo").await.unwrap();
    assert_eq!(r["tool"], "project_new");
    assert_eq!(h.last("project_new")["arguments"], json!({"name": "demo"}));

    // sessions: session_move needs a confirm, and nobody is attached
    let s = api.session_list().await.unwrap();
    assert_eq!(s.scope.as_deref(), Some("default"));
    assert_eq!(s.sessions.len(), 2);
    let mut confirms = op.confirms();
    let e = api.session_move("work").await.unwrap_err();
    assert_eq!(e.code(), "confirm_nobody");
    assert!(refusal(e).contains("denied: nobody attached to confirm"));
    let pending = confirms.try_recv().unwrap();
    assert_eq!(pending.tool, "session_move");
    assert!(!pending.id.is_empty());
    assert!(pending.request.is_some());

    // the grant and the host
    let g = op.grant().unwrap();
    assert_eq!(g.mode, jonggrang_sdk::Mode::Control);
    assert_eq!(op.mode(), Some(jonggrang_sdk::Mode::Control));
    let info = api.host_info().await.unwrap();
    assert_eq!(info["mode"], "control");
    assert!(info["paired_devices"].is_array(), "{info}");
    assert!(
        info["device"].as_str().unwrap().starts_with("api device"),
        "{info}"
    );

    // board, scoped to a project by the handle
    let p = op.with_project("demo");
    let board = p.api().team_status().await.unwrap();
    assert_eq!(board.agents[0].name, "worker-1");
    assert_eq!(board.leases[0].glob, "src/login/**");
    assert_eq!(
        h.last("team_status")["arguments"],
        json!({"project": "demo"})
    );
    let tasks = p.api().task_list().status("claimed").await.unwrap();
    assert_eq!(tasks[0].id, "login-form");
    assert_eq!(
        h.last("task_list")["arguments"],
        json!({"status": "claimed", "project": "demo"})
    );
    // An explicit project wins over the handle's.
    p.run(TaskListArgs::new().project("other")).await.unwrap();
    assert_eq!(
        h.last("task_list")["arguments"],
        json!({"project": "other"})
    );
    let t = p.api().task_get("login-form").await.unwrap();
    assert_eq!(t.paths.as_deref(), Some(&["src/login/**".to_string()][..]));
    let added = p
        .api()
        .task_add("Login form")
        .id("login-form")
        .paths(["src/login/**"])
        .deps(Vec::<String>::new())
        .await
        .unwrap();
    assert!(added.starts_with("added task login-form"), "{added}");
    assert_eq!(
        h.last("task_add")["arguments"],
        json!({"title": "Login form", "id": "login-form", "paths": ["src/login/**"], "deps": [], "project": "demo"})
    );
    p.run(TaskCancelArgs::new("dup", "login-form").replaced_by("login-form-2"))
        .await
        .unwrap();
    assert_eq!(
        h.last("task_cancel")["arguments"],
        json!({"reason": "dup", "task": "login-form", "replaced_by": "login-form-2", "project": "demo"})
    );

    // agents
    p.api()
        .agent_prompt("worker-1", "run the tests")
        .wait(5)
        .await
        .unwrap();
    assert_eq!(
        h.last("agent_prompt")["arguments"],
        json!({"agent": "worker-1", "text": "run the tests", "wait": 5, "project": "demo"})
    );

    // reviews
    let r = p
        .api()
        .review_approve("login-form")
        .note("ok")
        .await
        .unwrap();
    assert!(!r.is_empty());
    assert_eq!(
        h.last("review_approve")["arguments"],
        json!({"task": "login-form", "note": "ok", "project": "demo"})
    );

    // planning: team_set always needs a confirm
    let m = p
        .api()
        .memory_search()
        .query("login")
        .limit(3)
        .await
        .unwrap();
    assert!(m.is_array(), "{m}");
    let b = p.api().branch().action(BranchAction::List).await.unwrap();
    assert!(!b.is_null());
    let e = p.api().team_set().workers(2).await.unwrap_err();
    assert!(refusal(e).contains("team_set denied: nobody attached"));

    // candi
    let panes = api.pane_list().await.unwrap();
    assert_eq!(panes.panes[0].kind.as_deref(), Some("agent"));
    assert_eq!(panes.panes[0].agent.as_ref().unwrap()["name"], "lead");
    assert_eq!(api.pane_keys(["ctrl+c"], "w1:p1").await.unwrap(), "(ok)");
    api.layout(Preset::MainLeft, "w1:t1")
        .save(true)
        .await
        .unwrap();
    assert_eq!(
        h.last("layout")["arguments"],
        json!({"preset": "main-left", "tab": "w1:t1", "save": true})
    );
    let e = api.workspace_close("w1").await.unwrap_err();
    assert!(refusal(e).contains("denied: nobody attached"));

    // watching
    let page = p
        .api()
        .events_wait()
        .timeout(1)
        .kinds(["task"])
        .await
        .unwrap();
    assert_eq!(page.cursor, "c2");
    assert_eq!(page.events.len(), 2);

    // files
    let d = p.api().diff().max_bytes(100).await.unwrap();
    assert!(!d.is_empty());
    let f = p.api().files_read("README.md").await.unwrap();
    assert!(!f.is_empty());

    // raw: candi_call is listed in full mode only
    let e = api.candi_call("workspace.list").await.unwrap_err();
    assert!(refusal(e).contains("unknown tool"));

    op.close().await;
    session.close().await;
    h.d.shutdown().await;
}

#[tokio::test]
async fn read_only_refuses_write_tools_and_lists_only_read_tools() {
    let h = spec_host(false).await;
    let (session, op) = operator(&h, HostMode::ReadOnly).await;
    let listed = op.tools().await.unwrap();
    let spec = spec();
    let expected = spec["operator"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["modes"].as_array().unwrap().contains(&json!("read-only")))
        .count();
    assert_eq!(listed.len(), expected);
    for t in &listed {
        let info = jonggrang_sdk::api::ToolInfo::get(t["name"].as_str().unwrap()).unwrap();
        assert!(info.read_only(), "{}", info.name);
    }

    assert_eq!(op.api().team_status().await.unwrap().tasks.len(), 1);
    let e = op.api().task_add("x").await.unwrap_err();
    assert!(matches!(e, Error::ModeTooLow(_)), "{e:?}");
    assert_eq!(e.code(), "mode");
    assert_eq!(op.mode(), Some(jonggrang_sdk::Mode::ReadOnly));
    let info = op.api().host_info().await.unwrap();
    assert!(info.get("paired_devices").is_none(), "{info}");
    let e = op
        .api()
        .pane_send("w1:p1", "ls")
        .enter(true)
        .await
        .unwrap_err();
    assert!(matches!(e, Error::ModeTooLow(_)), "{e:?}");
    op.close().await;
    session.close().await;
    h.d.shutdown().await;
}

#[tokio::test]
async fn full_mode_runs_confirm_tools_and_the_raw_call() {
    let h = spec_host(false).await;
    let (session, op) = operator(&h, HostMode::Full).await;
    op.api().team_down().project("demo").await.unwrap();
    op.api().session_move("work").await.unwrap();
    let r = op
        .api()
        .candi_call("pane.list")
        .params(json!({"workspace": "w1"}))
        .await
        .unwrap();
    assert_eq!(r["tool"], "candi_call");
    assert_eq!(
        h.last("candi_call")["arguments"],
        json!({"method": "pane.list", "params": {"workspace": "w1"}})
    );
    op.close().await;
    session.close().await;
    h.d.shutdown().await;
}

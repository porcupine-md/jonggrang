//! Operator tools for one agent: transcript (+ the agent.transcript push),
//! agent state in team_status, the prompt queue, interrupt and
//! harness_status.
use crate::operator::*;
use crate::ToolOut;
use jg_core::agentstate::{AgentState, StateDetail};
use jg_hook::harness::state::PromptOption;
use jg_proto::{AgentInfo, AgentSession, Ledger, Role};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

const SESSION: &str = "scratch-op-agents";

fn cfg(mode: Mode, projects: Vec<PathBuf>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: SESSION.into(),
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

fn json_of(out: ToolOut) -> Value {
    serde_json::from_str(&out.unwrap()).unwrap()
}

/// A project with a board in workspace w1 and agents a2 (claude, pane
/// w1:p1) and a3 (pi, no pane).
fn project(d: &Path) -> PathBuf {
    let root = d.join("alpha");
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    std::fs::write(
        root.join(".jonggrang/runtime.json"),
        json!({"session": SESSION, "workspace": "w1", "board_pane": "w1:pB"}).to_string(),
    )
    .unwrap();
    let l = jg_core::SqliteLedger::open(&root).unwrap();
    for (id, kind, pane) in [("a2", "claude", Some("w1:p1")), ("a3", "pi", None)] {
        l.register_agent(AgentInfo {
            id: id.into(),
            name: format!("worker-{id}"),
            aliases: vec![],
            role: Role::Worker,
            kind: kind.into(),
            pane_id: pane.map(String::from),
            status: "working".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }
    root
}

/// A CLI that lists no projects and records every call.
struct Cli {
    calls: RefCell<Vec<Vec<String>>>,
}

impl Cli {
    fn run(&self, argv: &[String]) -> ToolOut {
        self.calls.borrow_mut().push(argv.to_vec());
        if argv == ["projects", "--json"] {
            return Ok(json!({"projects": []}).to_string());
        }
        Ok(json!({"pane_id": "w1:p1", "prompted": true, "via": "typed"}).to_string())
    }
}

/// A candi with one workspace w1: agent pane w1:p1 and the board.
struct Candi {
    calls: RefCell<Vec<(String, Value)>>,
}

impl Candi {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        match method {
            "workspace.list" => Ok(json!({"workspaces": [
                {"workspace_id": "w1", "number": 1, "label": "alpha", "focused": true}]})),
            "tab.list" => Ok(json!({"tabs": [
                {"tab_id": "w1:t1", "workspace_id": "w1", "label": "agents", "focused": true}]})),
            "pane.list" => Ok(json!({"panes": [
                {"pane_id": "w1:p1", "workspace_id": "w1", "tab_id": "w1:t1", "focused": true,
                 "agent": "claude", "agent_status": "working", "cwd": "/x"},
                {"pane_id": "w1:pB", "workspace_id": "w1", "tab_id": "w1:t1", "focused": false,
                 "agent_status": "unknown", "label": "board"}]})),
            "layout.export" => {
                Ok(json!({"layout": {"root": {"type": "pane", "pane_id": "w1:p1"}}}))
            }
            "pane.program_status" | "pane.process_info" => Err("unknown method".into()),
            _ => {
                self.calls.borrow_mut().push((method.into(), params));
                Ok(json!({"type": "ok"}))
            }
        }
    }
}

fn claude_line(uuid: &str, text: &str) -> String {
    format!(
        "{}\n",
        json!({"type": "assistant", "uuid": uuid, "timestamp": "2027-01-01T10:00:01Z",
               "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}})
    )
}

fn record_session(root: &Path, agent: &str, harness: &str, value: &str) {
    let l = jg_core::SqliteLedger::open(root).unwrap();
    l.record_agent_session(
        agent,
        &AgentSession {
            harness: harness.into(),
            kind: "path".into(),
            value: value.into(),
            root: root.display().to_string(),
        },
    )
    .unwrap();
}

#[test]
fn agent_transcript_pages_by_cursor_and_says_when_unsupported() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    let cli = Cli {
        calls: RefCell::new(vec![]),
    };
    let r = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);

    // No session recorded yet: a claude agent is supported, no events.
    let v = json_of(op.call("agent_transcript", &args(json!({"agent": "worker-a2"}))));
    assert_eq!(v["supported"], true);
    assert_eq!(v["events"], json!([]));
    assert_eq!(v["harness"], "claude");

    let log = d.path().join("s.jsonl");
    std::fs::write(
        &log,
        claude_line("u1", "first") + &claude_line("u2", "second"),
    )
    .unwrap();
    record_session(&root, "a2", "claude", log.to_str().unwrap());
    let v = json_of(op.call(
        "agent_transcript",
        &args(json!({"agent": "a2", "limit": 1})),
    ));
    assert_eq!(v["supported"], true);
    assert_eq!(v["events"].as_array().unwrap().len(), 1);
    assert_eq!(v["events"][0]["text"], "first");
    assert_eq!(v["events"][0]["kind"], "assistant");
    assert_eq!(v["more"], true);
    let cur = v["cursor"].as_str().unwrap().to_string();
    let v = json_of(op.call(
        "agent_transcript",
        &args(json!({"agent": "a2", "after": cur})),
    ));
    assert_eq!(v["events"][0]["text"], "second");
    assert_eq!(v["more"], false);
    let end = v["cursor"].as_str().unwrap().to_string();
    let v = json_of(op.call(
        "agent_transcript",
        &args(json!({"agent": "a2", "after": end})),
    ));
    assert_eq!(v["events"], json!([]));

    // opencode keeps no log jonggrang reads: supported false, not an error.
    record_session(&root, "a3", "opencode", log.to_str().unwrap());
    let v = json_of(op.call("agent_transcript", &args(json!({"agent": "worker-a3"}))));
    assert_eq!(v["supported"], false);
    assert_eq!(v["events"], json!([]));

    assert!(op
        .call(
            "agent_transcript",
            &args(json!({"agent": "a2", "after": "x"}))
        )
        .unwrap_err()
        .contains("cursor"));
    assert!(op
        .call("agent_transcript", &args(json!({"agent": "nobody"})))
        .unwrap_err()
        .contains("no agent nobody"));
}

#[test]
fn agent_transcript_is_scoped_to_the_operator_projects() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    let other = d.path().join("beta");
    std::fs::create_dir_all(&other).unwrap();
    let cli = Cli {
        calls: RefCell::new(vec![]),
    };
    let r = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![other.clone()]), &r);
    let e = op
        .call(
            "agent_transcript",
            &args(json!({"agent": "a2", "project": root.display().to_string()})),
        )
        .unwrap_err();
    assert!(e.contains("scope"), "{e}");
}

#[test]
fn team_status_carries_agent_state_and_the_question() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    let l = jg_core::SqliteLedger::open(&root).unwrap();
    l.set_agent_state(
        "a2",
        AgentState::NeedsInput,
        StateDetail {
            text: Some("Allow Bash: rm -rf target?".into()),
            answer_keys: vec!["1".into(), "2".into(), "3".into(), "4".into()],
            kind: Some("permission".into()),
            tool: Some("Bash".into()),
            target: Some("rm -rf target".into()),
            options: [
                "Yes",
                "Yes, and don't ask again",
                "Yes, and switch to auto mode",
                "No",
            ]
            .iter()
            .enumerate()
            .map(|(i, l)| PromptOption::new((i + 1).to_string(), *l))
            .collect(),
            options_source: Some("pane".into()),
            dialog: None,
            pending: Some(2),
        },
    )
    .unwrap();
    let cli = Cli {
        calls: RefCell::new(vec![]),
    };
    let r = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    let v = json_of(op.call("team_status", &Map::new()));
    let agents = v["agents"].as_array().unwrap();
    let a2 = agents.iter().find(|a| a["id"] == "a2").unwrap();
    assert_eq!(a2["state"], "needs_input");
    assert!(a2["state_since"].as_i64().unwrap() > 0);
    assert_eq!(a2["needs_input"]["text"], "Allow Bash: rm -rf target?");
    assert_eq!(
        a2["needs_input"]["answer_keys"],
        json!(["1", "2", "3", "4"])
    );
    assert_eq!(a2["needs_input"]["kind"], "permission");
    assert_eq!(a2["needs_input"]["tool"], "Bash");
    assert_eq!(a2["needs_input"]["target"], "rm -rf target");
    assert_eq!(a2["needs_input"]["options_source"], "pane");
    assert_eq!(a2["needs_input"]["dialog"], Value::Null);
    // Two parallel tool calls stacked their permission prompts.
    assert_eq!(a2["needs_input"]["pending"], 2);
    assert_eq!(
        a2["needs_input"]["options"][3],
        json!({"key": "4", "label": "No"})
    );
    let a3 = agents.iter().find(|a| a["id"] == "a3").unwrap();
    assert_eq!(a3["needs_input"], Value::Null);
    // The state change is a ledger event: events_wait / subscribe carry it.
    let evs = l.events_since(0).unwrap();
    assert!(evs.iter().any(|e| e.kind == "agent.state"), "{evs:?}");
}

#[test]
fn team_status_carries_last_tool_and_agent_state_events_push_it() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    let l = jg_core::SqliteLedger::open(&root).unwrap();
    // A Claude Edit (PostToolUse payload) and a Pi bash call.
    let edit = json!({"tool_name": "Edit", "tool_input": {"file_path": "/p/src/a.rs",
                      "old_string": "x", "new_string": "y\nz"}});
    let act = jg_hook::harness::state::tool_activity(&edit).unwrap();
    l.record_last_tool("a2", &act).unwrap();
    let pi = json!({"tool": "bash", "input": {"command": "npm test"}});
    l.record_last_tool("a3", &jg_hook::harness::state::tool_activity(&pi).unwrap())
        .unwrap();
    let cli = Cli {
        calls: RefCell::new(vec![]),
    };
    let r = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    let v = json_of(op.call("team_status", &Map::new()));
    let agents = v["agents"].as_array().unwrap();
    let a2 = agents.iter().find(|a| a["id"] == "a2").unwrap();
    assert_eq!(a2["last_tool"]["name"], "Edit");
    assert_eq!(a2["last_tool"]["input_summary"], "/p/src/a.rs");
    assert_eq!(a2["last_tool"]["added"], 2);
    assert_eq!(a2["last_tool"]["removed"], 1);
    assert!(a2["last_tool"]["at"].as_i64().unwrap() > 0);
    assert_eq!(a2["state"], "working");
    let a3 = agents.iter().find(|a| a["id"] == "a3").unwrap();
    assert_eq!(a3["last_tool"]["name"], "bash");
    assert_eq!(a3["last_tool"]["added"], Value::Null);
    // The push: an agent.state event carrying last_tool.
    let evs = l.events_since(0).unwrap();
    let pushed = evs
        .iter()
        .find(|e| e.kind == "agent.state" && e.agent.as_deref() == Some("a2"))
        .unwrap();
    assert_eq!(pushed.data["last_tool"]["input_summary"], "/p/src/a.rs");
}

#[test]
fn team_status_model_follows_the_live_model_and_shows_permission_mode() {
    if std::env::var("JG_CONTEXT_WINDOW").is_ok() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    if !root.join("jonggrang.yaml").exists() {
        // No context_budget: the global team file is not read.
        std::fs::write(root.join("jonggrang.yaml"), "max_agents: 2\n").unwrap();
    }
    let l = jg_core::SqliteLedger::open(&root).unwrap();
    l.set_agent_model(
        "a2",
        &jg_core::AgentModel {
            model: Some("haiku".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let cli = Cli {
        calls: RefCell::new(vec![]),
    };
    let r = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    // Before any report: the launch model, no permission mode.
    let v = json_of(op.call("team_status", &Map::new()));
    let a2 = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "a2")
        .unwrap()
        .clone();
    assert_eq!(a2["model"], "haiku");
    assert_eq!(a2["launch_model"], "haiku");
    assert_eq!(a2["permission_mode"], Value::Null);
    // After `/model opus[1m]`: the hook saw the new model in the
    // transcript (context state) and recorded it with the payload's mode.
    let st = jg_hook::ContextState {
        tokens: 300_000,
        peak: 300_000,
        model: Some("haiku".into()),
        live_model: Some("claude-opus-5-5[1m]".into()),
        ..Default::default()
    };
    st.save(&root, "a2");
    l.heartbeat("a2", None, Some(0.3)).unwrap();
    l.record_agent_runtime("a2", st.live_model.as_deref(), Some("acceptEdits"))
        .unwrap();
    let v = json_of(op.call("team_status", &Map::new()));
    let a2 = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "a2")
        .unwrap()
        .clone();
    assert_eq!(a2["model"], "claude-opus-5-5[1m]");
    assert_eq!(a2["launch_model"], "haiku");
    assert_eq!(a2["permission_mode"], "acceptEdits");
    // The budget follows the live model's window, not haiku's 200k.
    assert_eq!(a2["context_budget"], 1_000_000);
    assert_eq!(a2["context_tokens"], 300_000);
    // Pi (a3) reports neither.
    let a3 = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "a3")
        .unwrap()
        .clone();
    assert_eq!(a3["permission_mode"], Value::Null);
    // The change was pushed as agent.state with the model fields.
    let evs = l.events_since(0).unwrap();
    let pushed = evs
        .iter()
        .rfind(|e| e.kind == "agent.state" && e.agent.as_deref() == Some("a2"))
        .unwrap();
    assert_eq!(pushed.data["model"], "claude-opus-5-5[1m]");
    assert_eq!(pushed.data["launch_model"], "haiku");
    assert_eq!(pushed.data["permission_mode"], "acceptEdits");
}

#[test]
fn agent_prompt_queues_for_a_busy_agent_and_the_queue_tools_manage_it() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    let l = jg_core::SqliteLedger::open(&root).unwrap();
    let cli = Cli {
        calls: RefCell::new(vec![]),
    };
    let candi = Candi {
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| candi.call(m, p),
        |a: &[String]| cli.run(a),
    );
    // A prompt typed now checks the project's candi session runs.
    let op = Operator::new(cfg(Mode::Full, vec![root.clone()]), &r).with_candi(&c);

    // Idle (no state reported): typed now through `jonggrang pane prompt`.
    let v = json_of(op.call("agent_prompt", &args(json!({"agent": "a2", "text": "hi"}))));
    assert_eq!(v["prompted"], true);
    assert!(cli
        .calls
        .borrow()
        .iter()
        .any(|c| c.iter().any(|x| x == "prompt")));
    let typed = cli.calls.borrow().len();

    // Working: queued by default.
    l.set_agent_state("a2", AgentState::Working, StateDetail::default())
        .unwrap();
    let v = json_of(op.call(
        "agent_prompt",
        &args(json!({"agent": "worker-a2", "text": "also add a test"})),
    ));
    assert_eq!(v["queued"], true);
    assert_eq!(v["position"], 1);
    assert_eq!(v["agent"], "a2");
    let first = v["queued_id"].as_i64().unwrap();
    // queue: false types it now even while busy.
    json_of(op.call(
        "agent_prompt",
        &args(json!({"agent": "a2", "text": "now", "queue": false})),
    ));
    assert_eq!(cli.calls.borrow().len(), typed + 1);
    let v = json_of(op.call(
        "agent_prompt",
        &args(json!({"agent": "a2", "text": "second", "queue": true})),
    ));
    let second = v["queued_id"].as_i64().unwrap();
    assert_eq!(v["position"], 2);

    let v = json_of(op.call("agent_prompt_list", &args(json!({"agent": "a2"}))));
    let ps = v["prompts"].as_array().unwrap();
    assert_eq!(ps.len(), 2);
    assert_eq!(ps[0]["id"], first);
    assert_eq!(ps[0]["sender"], OPERATOR);
    assert_eq!(ps[0]["name"], "worker-a2");

    let v = json_of(op.call(
        "agent_prompt_send_now",
        &args(json!({"id": second, "interrupt": true})),
    ));
    assert_eq!(v["prompt"]["now"], true);
    assert_eq!(v["prompt"]["interrupt"], true);
    let v = json_of(op.call("agent_prompt_list", &Map::new()));
    assert_eq!(v["prompts"][0]["id"], second, "send-now goes first");

    let v = json_of(op.call("agent_prompt_cancel", &args(json!({"id": first}))));
    assert_eq!(v["prompt"]["status"], "cancelled");
    assert!(op
        .call("agent_prompt_cancel", &args(json!({"id": first})))
        .is_err());
    let v = json_of(op.call("agent_prompt_list", &Map::new()));
    assert_eq!(v["prompts"].as_array().unwrap().len(), 1);
    let evs = l.events_since(0).unwrap();
    assert!(evs.iter().any(|e| e.kind == "agent.prompt"), "{evs:?}");

    // Read-only mode lists the queue but cannot change it.
    let ro = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    assert!(ro.call("agent_prompt_list", &Map::new()).is_ok());
    for t in [
        "agent_prompt_cancel",
        "agent_prompt_send_now",
        "agent_interrupt",
    ] {
        assert!(
            ro.call(t, &args(json!({"id": second, "agent": "a2"})))
                .is_err(),
            "{t}"
        );
    }
}

#[test]
fn agent_interrupt_presses_esc_in_the_agent_pane() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    let cli = Cli {
        calls: RefCell::new(vec![]),
    };
    let candi = Candi {
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| candi.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Control, vec![root.clone()]), &r).with_candi(&c);
    let v = json_of(op.call("agent_interrupt", &args(json!({"agent": "worker-a2"}))));
    assert_eq!(v["interrupted"], true);
    assert_eq!(v["pane"], "w1:p1");
    let calls = candi.calls.borrow();
    let (m, p) = calls.iter().find(|(m, _)| m == "pane.send_keys").unwrap();
    assert_eq!(m, "pane.send_keys");
    assert_eq!(p["pane_id"], "w1:p1");
    assert_eq!(p["keys"], json!(["esc"]));
    drop(calls);
    // No confirm was needed (control mode would have asked and failed).
    let e = op
        .call("agent_interrupt", &args(json!({"agent": "a3"})))
        .unwrap_err();
    assert!(e.contains("has no pane"), "{e}");
}

#[test]
fn agent_transcript_growth_is_pushed_as_an_event() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    let log = d.path().join("s.jsonl");
    std::fs::write(&log, claude_line("u1", "first")).unwrap();
    record_session(&root, "a2", "claude", log.to_str().unwrap());
    let cli = Cli {
        calls: RefCell::new(vec![]),
    };
    let candi = Candi {
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| candi.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r).with_candi(&c);
    let wait = |cursor: &str| {
        let v = json_of(op.call(
            "events_wait",
            &args(json!({"cursor": cursor, "timeout": 0, "kinds": ["agent.transcript"]})),
        ));
        (
            v["cursor"].as_str().unwrap().to_string(),
            v["events"].as_array().unwrap().clone(),
        )
    };
    let (cur, evs) = wait("");
    assert!(evs.is_empty(), "{evs:?}");
    let first_end = std::fs::metadata(&log).unwrap().len();
    // A partial line is not announced: only complete lines count.
    let line = claude_line("u2", "second");
    let (head, tail) = line.split_at(10);
    std::fs::write(&log, claude_line("u1", "first") + head).unwrap();
    let (cur, evs) = wait(&cur);
    assert!(evs.is_empty(), "{evs:?}");
    std::fs::write(&log, claude_line("u1", "first") + head + tail).unwrap();
    let (_, evs) = wait(&cur);
    assert_eq!(evs.len(), 1, "{evs:?}");
    let e = &evs[0];
    assert_eq!(e["kind"], "agent.transcript");
    assert_eq!(e["agent"], "a2");
    assert_eq!(e["project"], root.display().to_string());
    assert_eq!(e["data"]["harness"], "claude");
    assert_eq!(e["data"]["from"], format!("{first_end}.0"));
    let end = std::fs::metadata(&log).unwrap().len();
    assert_eq!(e["data"]["cursor"], format!("{end}.0"));
    assert!(e.get("text").is_none() && e["data"].get("events").is_none());
    // The announced cursor reads the new events.
    let v = json_of(op.call(
        "agent_transcript",
        &args(json!({"agent": "a2", "after": e["data"]["from"]})),
    ));
    assert_eq!(v["events"][0]["text"], "second");
}

#[test]
fn harness_status_reports_every_harness_without_reading_credentials() {
    let v = json_of(
        Operator::new(cfg(Mode::ReadOnly, vec![]), &|_: &[String]| {
            Ok(String::new())
        })
        .call("harness_status", &Map::new()),
    );
    let hs = v["harnesses"].as_array().unwrap();
    let names: Vec<&str> = hs.iter().map(|h| h["harness"].as_str().unwrap()).collect();
    assert_eq!(names, ["claude", "codex", "pi", "opencode"]);
    for h in hs {
        assert!(h["installed"].is_boolean());
        assert!(
            h["logged_in"].is_boolean() || h["logged_in"] == "unknown",
            "{h}"
        );
        assert!(h["how"].is_string());
        let src = h["logged_in_source"].as_str().unwrap();
        assert!(
            ["credential_file", "env", "none", "unknown"].contains(&src),
            "{h}"
        );
        assert_eq!(h["logged_in"] == "unknown", src == "unknown", "{h}");
        assert_eq!(h["path"].is_null(), h["installed"] == false, "{h}");
    }
    assert_eq!(hs[0]["transcript"], true);
    assert_eq!(hs[2]["transcript"], true);
    assert_eq!(hs[3]["transcript"], false);
    // host_info carries the summary (no path or version).
    let hi = Operator::new(cfg(Mode::ReadOnly, vec![]), &|_: &[String]| {
        Ok(String::new())
    })
    .host_info();
    let sum = hi["harnesses"].as_array().unwrap();
    assert_eq!(sum.len(), 4);
    assert!(sum[0].get("version").is_none());
}

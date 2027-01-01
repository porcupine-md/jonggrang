//! Coverage: every tool in the API spec (docs/api/jonggrang-api.json) has a
//! typed method with the spec's arguments, and the generated code is what
//! gen/gen_api.py makes from the spec today. Fails when the spec gains a
//! tool (or an argument) the SDK lacks: run
//! `python3 crates/jonggrang-sdk/gen/gen_api.py`.

use std::collections::BTreeSet;
use std::path::Path;

use jonggrang_sdk::api::{self, ToolInfo, TOOLS};
use serde_json::Value;

fn spec() -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/api/jonggrang-api.json");
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

#[test]
fn every_spec_tool_has_a_typed_method() {
    let spec = spec();
    let tools = spec["operator"]["tools"].as_array().unwrap();
    let in_spec: BTreeSet<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let in_sdk: BTreeSet<&str> = TOOLS.iter().map(|t| t.name).collect();
    let missing: Vec<_> = in_spec.difference(&in_sdk).collect();
    let extra: Vec<_> = in_sdk.difference(&in_spec).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "the SDK lacks {missing:?} and has {extra:?} the spec does not: run python3 crates/jonggrang-sdk/gen/gen_api.py"
    );
    let groups: BTreeSet<String> = spec["operator"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap().to_string())
        .collect();

    for t in tools {
        let name = t["name"].as_str().unwrap();
        let info = ToolInfo::get(name).unwrap();
        let schema = &t["inputSchema"];
        let mut args: Vec<String> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        args.sort();
        let mut req = strs(&schema["required"]);
        req.sort();
        assert_eq!(info.args, args, "{name}: arguments");
        assert_eq!(info.required, req, "{name}: required arguments");
        assert_eq!(info.modes, strs(&t["modes"]), "{name}: modes");
        assert_eq!(info.group, t["group"], "{name}: group");
        assert!(groups.contains(info.group), "{name}: group {}", info.group);
        assert_eq!(info.confirm, t["confirm"]["control"], "{name}: confirm");
        let text = t["result"]["content"] == "text";
        assert_eq!(
            info.output == "String",
            text,
            "{name}: a text tool returns String"
        );

        // The spec's example decodes as the typed result.
        let ex = &t["result"]["example"];
        if !ex.is_null() {
            let raw = match ex {
                Value::String(s) => s.clone(),
                v => v.to_string(),
            };
            let r = api::__decode(name, raw).expect("decodable");
            assert!(r.is_ok(), "{name}: the spec example does not decode: {r:?}");
        }
    }
    assert!(api::__decode("no_such_tool", String::new()).is_none());
}

#[test]
fn argument_structs_serialize_as_the_spec_names_them() {
    use api::*;
    let v = serde_json::to_value(
        AgentPromptArgs::new("worker-1", "hi")
            .wait(30)
            .project("demo"),
    )
    .unwrap();
    assert_eq!(
        v,
        serde_json::json!({"agent": "worker-1", "text": "hi", "wait": 30, "project": "demo"})
    );
    let v = serde_json::to_value(
        LayoutArgs::new(Preset::MainLeft, "w1:t1").board(BoardPlacement::None),
    )
    .unwrap();
    assert_eq!(
        v,
        serde_json::json!({"preset": "main-left", "tab": "w1:t1", "board": "none"})
    );
    let v = serde_json::to_value(PaneKeysArgs::new(["ctrl+c", "enter"], "w1:p2")).unwrap();
    assert_eq!(
        v,
        serde_json::json!({"keys": ["ctrl+c", "enter"], "pane": "w1:p2"})
    );
    // Unset optional arguments are not sent.
    assert_eq!(
        serde_json::to_value(TaskListArgs::new()).unwrap(),
        serde_json::json!({})
    );
    assert_eq!(Preset::MainTop.as_str(), "main-top");
}

#[test]
fn generated_code_matches_the_spec() {
    let gen = Path::new(env!("CARGO_MANIFEST_DIR")).join("gen/gen_api.py");
    let out = std::process::Command::new("python3")
        .arg(&gen)
        .arg("--check")
        .output()
        .expect("python3");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The spec example of `tool`, as its result text.
fn example(tool: &str) -> String {
    let spec = spec();
    let t = spec["operator"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == tool)
        .unwrap()
        .clone();
    t["result"]["example"].to_string()
}

#[test]
fn typed_results_carry_the_spec_example_fields() {
    use api::Tool;
    let b = api::TeamStatusArgs::decode(example("team_status")).unwrap();
    let a = &b.agents[0];
    assert_eq!(a.task.as_deref(), Some("login-form"));
    assert_eq!(a.harness.as_deref(), Some("claude"));
    assert_eq!(a.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(a.launch_model.as_deref(), Some("opus"));
    assert_eq!(a.permission_mode.as_deref(), Some("default"));
    assert_eq!(
        b.agents[1].permission_mode.as_deref(),
        Some("plan"),
        "a second agent in plan mode"
    );
    assert_eq!(a.state.as_deref(), Some("working"));
    assert_eq!(a.state_since, Some(1798786090));
    assert!(a.needs_input.is_none());
    let n = b.agents[1].needs_input.as_ref().unwrap();
    assert_eq!(n.kind.as_deref(), Some("permission"));
    assert_eq!(n.tool.as_deref(), Some("Bash"));
    assert_eq!(n.target.as_deref(), Some("cargo clean -p app"));
    assert_eq!(n.options.len(), 4);
    assert_eq!(n.options[3].key, "4");
    assert!(n.options[3].label.starts_with("No"));
    assert_eq!(n.options_source.as_deref(), Some("pane"));
    assert_eq!(n.answer_keys, ["1", "2", "3", "4"]);
    assert_eq!(
        n.pending,
        Some(2),
        "stacked prompts: the spec example's pending"
    );
    assert!(
        n.extra.is_empty(),
        "every needs_input field is typed: {:?}",
        n.extra
    );
    // Fields a newer host adds are kept, not dropped.
    let newer: api::NeedsInput = serde_json::from_value(serde_json::json!({
        "kind": "permission", "options": [{"key": "1", "label": "Yes", "hotkey": "y"}],
        "pending": null, "since_ms": 5}))
    .unwrap();
    assert_eq!(newer.pending, None);
    assert_eq!(newer.extra["since_ms"], 5);
    assert_eq!(newer.options[0].extra["hotkey"], "y");
    let u = a.usage.as_ref().unwrap();
    assert_eq!((u.tokens, u.cost_usd), (64600, Some(0.42)));

    let t = &b.tasks[0];
    assert_eq!(t.claimed_at, Some(1798786000));
    assert_eq!(t.files, Some(3));
    assert_eq!(t.commit, None);
    let g = api::TaskGetArgs::decode(example("task_get")).unwrap();
    assert_eq!(g.commit.as_deref(), Some("3f2a9c1d7e"));
    assert!(g.gate.as_ref().unwrap().passed);
    let lr = api::LeaseRequestsArgs::decode(example("lease_requests")).unwrap();
    assert_eq!(lr.requests[0].id, 4);
    assert_eq!(lr.requests[0].to_agent, "worker-2");
    assert_eq!(lr.requests[0].glob, "src/api/**");
    assert!(api::TaskListArgs::decode("[]".to_string())
        .unwrap()
        .is_empty());

    let q = api::ReviewListArgs::decode(example("review_list")).unwrap();
    assert_eq!(q.approvals[0].task, "login-form");
    let lanes = &q.approvals[0].lanes;
    assert_eq!(lanes[0].reviewer.as_deref(), Some("reviewer-1"));
    assert_eq!(lanes[1].reviewer, None);
    assert_eq!(q.reviewers[0].lane, "code");

    let m = api::MemoryGetArgs::decode(example("memory_get")).unwrap();
    assert!(m.head);
    assert_eq!(m.node.by.task.as_deref(), Some("store-tests"));
    let hits = api::MemorySearchArgs::decode(example("memory_search")).unwrap();
    assert_eq!(hits[0].node.kind, "gotcha");

    let s = api::AgentStopArgs::decode(example("agent_stop")).unwrap();
    assert_eq!(s.requeued.as_deref(), Some("login-form"));
    let l = api::AgentAddArgs::decode(example("agent_add")).unwrap();
    assert_eq!(l.pane_id.as_deref(), Some("w1:p9"));
    let p = api::AgentPromptArgs::decode(example("agent_prompt")).unwrap();
    assert!(p.queued);
    assert_eq!(p.queued_id, Some(12));
    assert_eq!(p.position, Some(1));
    let tr = api::AgentTranscriptArgs::decode(example("agent_transcript")).unwrap();
    assert!(tr.supported);
    assert_eq!(tr.cursor, "48213.0");
    assert_eq!(tr.events[0].kind, "tool_use");
    assert_eq!(tr.events[0].name.as_deref(), Some("Edit"));
    let q = api::AgentPromptListArgs::decode(example("agent_prompt_list")).unwrap();
    assert_eq!(q.prompts[0].id, 12);
    assert_eq!(q.prompts[0].sender, "operator");
    let h = api::HarnessStatusArgs::decode(example("harness_status")).unwrap();
    assert_eq!(h.harnesses[0].harness, "claude");
    assert_eq!(h.harnesses[0].logged_in, serde_json::json!(true));
    assert_eq!(
        h.harnesses[0].logged_in_source.as_deref(),
        Some("credential_file")
    );
    let r = api::TaskRetryArgs::decode(example("task_retry")).unwrap();
    assert_eq!(r.status.as_deref(), Some("queued"));
    let t = api::TeamGetArgs::decode(example("team_get")).unwrap();
    assert_eq!(t.answers.max_agents, Some(6));
    assert_eq!(t.answers.lead, "claude");
}

/// A recorded result of `tool` from tests/data/typed_results.json.
fn recorded(tool: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/typed_results.json");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    v[tool].to_string()
}

#[test]
fn every_tool_with_a_result_schema_decodes_typed() {
    let spec = spec();
    for t in spec["operator"]["tools"].as_array().unwrap() {
        let name = t["name"].as_str().unwrap();
        let Some(title) = t["result"]["schema"]["title"].as_str() else {
            continue;
        };
        let info = ToolInfo::get(name).unwrap();
        assert_eq!(info.output, title, "{name}: typed as its schema's title");
        let r = api::__decode(name, recorded(name)).unwrap();
        assert!(
            r.is_ok(),
            "{name}: the recorded result does not decode: {r:?}"
        );
    }
}

#[test]
fn recorded_results_decode_into_their_fields() {
    use api::Tool;
    let f = api::FilesListArgs::decode(recorded("files_list")).unwrap();
    assert_eq!((f.total, f.next_offset, f.capped), (7, Some(2), Some(true)));
    assert_eq!(f.entries[0].r#type, "file");
    assert_eq!(f.entries[0].size, Some(21));
    assert_eq!(f.entries[0].git.as_deref(), Some(" M"));
    assert_eq!(f.entries[1].git_changed, Some(true));
    assert_eq!(f.entries[1].size, None);

    let g = api::GrepArgs::decode(recorded("grep")).unwrap();
    assert!(g.truncated);
    assert_eq!(
        (g.matches[0].path.as_str(), g.matches[0].line),
        ("README.md", 2)
    );

    let s = api::GitStatusArgs::decode(recorded("git_status")).unwrap();
    assert!(s.detached);
    assert_eq!(s.branch, None);
    assert_eq!(s.staged[0].from.as_deref(), Some("src/a.txt"));
    assert_eq!(s.unstaged[0].status, "modified");
    assert_eq!(s.untracked, ["src/new.txt"]);

    let l = api::GitLogArgs::decode(recorded("git_log")).unwrap();
    assert_eq!(l.commits[0].short, "3d0fa85");
    assert!(l.commits[0].parents.is_empty());
    assert_eq!(l.next_offset, Some(1));

    let b = api::GitBranchesArgs::decode(recorded("git_branches")).unwrap();
    assert_eq!(b.current.as_deref(), Some("main"));
    assert!(b.branches[1].upstream_gone);
    assert_eq!((b.branches[1].ahead, b.branches[1].behind), (2, 1));

    let d = api::GitDiffArgs::decode(recorded("git_diff")).unwrap();
    assert_eq!(d.total_files, 2);
    let file = &d.files[0];
    assert_eq!(file.from.as_deref(), Some("src/a.txt"));
    assert_eq!(file.truncated, Some(true));
    assert_eq!(file.hunks[0].lines, [" one", "+two"]);
    assert_eq!(file.hunks[0].new_lines, 2);

    let h = api::HostInfoArgs::decode(recorded("host_info")).unwrap();
    assert_eq!(h.os, "macos");
    assert_eq!((h.uptime_secs, h.path.as_deref()), (None, None));
    assert_eq!(h.harnesses[1].logged_in, serde_json::json!("unknown"));
    assert_eq!(
        (h.device.as_deref(), h.paired_devices.as_ref()),
        (None, None)
    );
    let h = api::HostInfoArgs::decode(example("host_info")).unwrap();
    assert_eq!(h.uptime_secs, Some(86400));
    assert_eq!(h.paired_devices.unwrap(), ["laptop"]);

    let l = api::SessionListArgs::decode(recorded("session_list")).unwrap();
    assert!(l.sessions[0].default);
    let m = api::SessionMoveArgs::decode(recorded("session_move")).unwrap();
    assert_eq!(m.moved, serde_json::json!("started"));
    assert_eq!(
        m.log.as_deref(),
        Some("/home/me/.local/state/jonggrang/move.log")
    );
    let m = api::SessionMoveArgs::decode(example("session_move")).unwrap();
    assert_eq!((m.moved, m.up_exit), (serde_json::json!(true), Some(0)));
    let c = api::SessionCreateArgs::decode(recorded("session_create")).unwrap();
    assert!(c.created);
    assert_eq!(c.session.name, "work");
    let r = api::SessionRenameArgs::decode(recorded("session_rename")).unwrap();
    assert_eq!(
        (r.from.as_str(), r.session.name.as_str()),
        ("work", "client")
    );
    let k = api::SessionKillArgs::decode(recorded("session_kill")).unwrap();
    assert!(!k.killed);
    assert_eq!(k.deleted, Some(true));

    // Unknown keys land in extra, not an error.
    let g = api::GrepArgs::decode(
        r#"{"pattern": "x", "path": "", "matches": [], "truncated": false, "took_ms": 3}"#.into(),
    )
    .unwrap();
    assert_eq!(g.extra["took_ms"], 3);
}

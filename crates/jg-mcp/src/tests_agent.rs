//! Tests for `tools_agent.rs`: the lead's team tools shell out to the
//! `jonggrang agent …` CLI (a recording script via `JONGGRANG_BIN`).
//! Fixtures (`FakeLedger`, `FakeInbox`, `call`, `worker`, `ident`, …) come
//! from `tests.rs`.
use crate::tests::*;
use jg_proto::Role;
use serde_json::json;

/// Tool names `tools_agent::defs()` lists, in order. `tests.rs` checks the full
/// `tools/list` against core tools followed by each module's `TOOLS`.
pub(crate) const TOOLS: &[&str] = &[
    "agent_add",
    "agent_stop",
    "agent_restart",
    "agent_forget",
    "agent_hide",
    "agent_show",
    "agent_place",
    "agent_rename",
];

#[test]
fn defs_match_tools() {
    let names: Vec<String> = crate::tools_agent::defs()
        .iter()
        .map(|d| d["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(names, TOOLS);
}

/// The only test here that sets `JONGGRANG_BIN` (process-global): every
/// binary-calling check lives in it so parallel tests cannot race on it.
#[test]
fn lead_tools_are_lead_only_and_call_the_binary() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("jg");
    let log = dir.path().join("args");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho \"$*\" >> {}\necho '{{}}'\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let prev = std::env::var_os("JONGGRANG_BIN");
    std::env::set_var("JONGGRANG_BIN", &script);
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let lead = ident(Some("lead"), Some(Role::Lead));
    let calls = || -> Vec<String> {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    };

    // Workers are refused and nothing runs.
    for (tool, args) in [
        ("agent_add", json!({"name": "w9"})),
        ("agent_stop", json!({"agent": "w9"})),
        ("agent_restart", json!({"agent": "w9"})),
        ("agent_forget", json!({"all": true})),
        ("agent_hide", json!({"agent": "w9"})),
        ("agent_show", json!({"all": true})),
        ("agent_place", json!({"agents": ["w9"], "to": "tab"})),
    ] {
        let (t, err) = call(tool, args, &worker(), &l, &i);
        assert!(err && t.contains("only the lead"), "{tool}: {t}");
    }
    assert!(calls().is_empty(), "a refused call must not run the binary");

    let ok = |tool: &str, args: serde_json::Value| {
        let (t, err) = call(tool, args, &lead, &l, &i);
        assert!(!err, "{tool}: {t}");
    };
    ok(
        "agent_add",
        json!({"role": "reviewer", "harness": "claude", "tab": "team"}),
    );
    ok(
        "agent_add",
        json!({"harness": "pi", "name": "w9", "save": true}),
    );
    ok("agent_add", json!({}));
    ok("agent_add", json!({"fresh": true}));
    ok(
        "agent_add",
        json!({"role": "reviewer", "harness": "pi", "model": "openai/gpt-5.5", "effort": "high"}),
    );
    ok("agent_add", json!({"profile": "deep"}));
    ok("agent_stop", json!({"agent": "w9"}));
    ok("agent_restart", json!({"agent": "w9"}));
    ok("agent_forget", json!({"agent": "w9"}));
    ok("agent_forget", json!({"all": true}));
    ok("agent_hide", json!({"agent": "w9"}));
    ok("agent_hide", json!({"all": true}));
    ok("agent_show", json!({"agent": "w9"}));
    ok("agent_show", json!({"all": true}));
    ok("agent_add", json!({"placement": "role"}));
    ok(
        "agent_place",
        json!({"agents": ["worker-1", "worker-2"], "to": "pane", "tab": "duo", "layout": "columns", "save": true}),
    );
    ok("agent_place", json!({"agents": ["all"], "to": "tab"}));
    assert_eq!(
        calls(),
        [
            "agent add --role reviewer --harness claude --json --tab team",
            "agent add --role worker --harness pi --json --name w9 --save",
            // No harness given: the CLI may reuse a gone worker of any harness.
            "agent add --role worker --json",
            "agent add --role worker --json --fresh",
            "agent add --role reviewer --harness pi --effort high --model openai/gpt-5.5 --json",
            "agent add --role worker --profile deep --json",
            "agent stop w9 --json",
            "agent restart w9 --json",
            "agent forget w9 --json",
            "agent prune --json",
            "agent hide w9 --json",
            "agent hide --all --json",
            "agent show w9 --json",
            "agent show --all --json",
            "agent add --role worker --json --placement role",
            "agent place --to pane --tab duo --layout columns --save --json -- worker-1 worker-2",
            "agent place --to tab --json -- all",
        ]
    );

    // Bad arguments refuse without running anything.
    let before = calls().len();
    for (tool, args, want) in [
        ("agent_hide", json!({}), "pass agent, or all"),
        (
            "agent_show",
            json!({"agent": "w9", "all": true}),
            "not both",
        ),
        ("agent_forget", json!({"all": "yes"}), "true or false"),
        ("agent_add", json!({"save": 1}), "true or false"),
        ("agent_add", json!({"fresh": "y"}), "true or false"),
        ("agent_add", json!({"harness": "nosuch"}), "claude, pi"),
        ("agent_add", json!({"effort": "turbo"}), "unknown effort"),
        ("agent_restart", json!({}), "agent"),
        (
            "agent_add",
            json!({"placement": "side"}),
            "tab, role or pane",
        ),
        (
            "agent_place",
            json!({"agents": [], "to": "tab"}),
            "at least one",
        ),
        (
            "agent_place",
            json!({"agents": ["w9"], "to": "left"}),
            "tab, role or pane",
        ),
        ("agent_place", json!({"to": "tab"}), "agents"),
    ] {
        let (t, err) = call(tool, args, &lead, &l, &i);
        assert!(err && t.contains(want), "{tool}: {t}");
    }
    assert_eq!(calls().len(), before);

    match prev {
        Some(v) => std::env::set_var("JONGGRANG_BIN", v),
        None => std::env::remove_var("JONGGRANG_BIN"),
    }
}

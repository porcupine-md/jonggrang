//! Harness adapters A: omp, gemini, qwen, copilot, droid, kimi.
//!
//! The binaries are not installed where these tests run: every payload is a
//! fixture built from the harness's documented hook protocol (see each
//! module's doc comment for the URLs), and the launch files are checked for
//! the shape those docs describe.
mod fakes;

use fakes::{task, FakeInbox, FakeLedger};
use jg_hook::*;
use jg_proto::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn tmp() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = std::fs::canonicalize(d.path()).unwrap();
    (d, p)
}

fn norm(kind: &str, event: HookEvent, payload: Value) -> HookInput {
    normalize(kind, event, &payload.to_string()).unwrap()
}

fn ident(agent: &str, root: &Path) -> Identity {
    Identity {
        agent: Some(agent.into()),
        role: Some(Role::Worker),
        root: root.to_path_buf(),
    }
}

/// A ledger where `other`'s task t9 leases `src/theirs/**` and `me` runs t1
/// on `src/mine/**`.
fn ledger(root: &Path) -> FakeLedger {
    FakeLedger::new(root)
        .with_task(task(
            "t1",
            Some("me"),
            TaskStatus::Running,
            &["src/mine/**"],
        ))
        .with_task(task(
            "t9",
            Some("other"),
            TaskStatus::Running,
            &["src/theirs/**"],
        ))
}

fn run_hook(kind: &str, event: HookEvent, payload: Value, root: &Path) -> HookOutput {
    let l = ledger(root);
    run(
        kind,
        event,
        &payload.to_string(),
        &ident("me", root),
        &l,
        &FakeInbox::default(),
    )
}

fn json_file(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

const BIN: &str = "/opt/jg/jonggrang";

/// A project `<tmp>/p` with jonggrang's config dir at `<tmp>/home`.
fn launch(kind: &str) -> (tempfile::TempDir, PathBuf, harness::Launch) {
    let (d, base) = tmp();
    let root = base.join("p");
    std::fs::create_dir_all(&root).unwrap();
    let l = harness::launch_in(kind, &root, Path::new(BIN), &base.join("home")).unwrap();
    (d, root, l)
}

fn arg_after<'a>(l: &'a harness::Launch, flag: &str) -> &'a str {
    let i = l
        .args
        .iter()
        .position(|a| a == flag)
        .unwrap_or_else(|| panic!("{flag} in {:?}", l.args));
    &l.args[i + 1]
}

fn env_of<'a>(l: &'a harness::Launch, k: &str) -> &'a str {
    l.env
        .iter()
        .find(|(n, _)| n == k)
        .map(|(_, v)| v.as_str())
        .unwrap_or_else(|| panic!("{k} in {:?}", l.env))
}

fn stdout_json(o: &HookOutput) -> Value {
    serde_json::from_str(&o.stdout).unwrap_or_else(|e| panic!("{e}: {:?}", o.stdout))
}

fn block(r: &str) -> HookDecision {
    HookDecision::Block { reason: r.into() }
}

fn ctx(c: &str) -> HookDecision {
    HookDecision::Allow {
        context: Some(c.into()),
    }
}

const ALLOW: HookDecision = HookDecision::Allow { context: None };

#[test]
fn adapters_a_registry() {
    for (k, prefix, mcp) in [
        ("omp", "jg_", false),
        ("gemini", "mcp_jonggrang_", true),
        ("qwen", "mcp__jonggrang__", true),
        ("copilot", "jonggrang-", true),
        ("kimi", "", true),
    ] {
        assert!(harness::KINDS.contains(&k), "{k}");
        let s = harness::require(k).unwrap();
        assert_eq!(s.tools.prefix(), prefix, "{k}");
        assert_eq!(s.tools.via_mcp(), mcp, "{k}");
        assert!(!harness::needs_project_files(k), "{k}: launch-only");
        // Nothing to write into a project.
        let (_d, root) = tmp();
        assert!(install(k, &root, Path::new(BIN)).is_err(), "{k}");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "{k}");
        // Yolo asks nothing; without it the harness asks.
        assert_ne!((s.launch_args)(true), (s.launch_args)(false), "{k}");
    }
    // droid stays a stub: no MCP without writing ~/.factory or the project.
    assert!(!harness::KINDS.contains(&"droid"));
    assert!(!harness::get("droid").unwrap().available);
}

// ───────────────────────────── omp ─────────────────────────────

#[test]
fn omp_extension_is_the_pi_extension_adapted() {
    let (_d, _root, l) = launch("omp");
    let p = PathBuf::from(arg_after(&l, "--extension"));
    assert!(
        p.ends_with("jonggrang.ts") && p.to_str().unwrap().contains("/home/harness/omp/"),
        "{p:?}"
    );
    let src = std::fs::read_to_string(&p).unwrap();
    assert!(
        src.starts_with("// jonggrang — omp extension"),
        "{}",
        &src[..80]
    );
    assert!(src.contains(r#"const BIN: string = "/opt/jg/jonggrang";"#));
    assert!(src.contains(r#"["hook", event, "--agent", "omp"]"#));
    assert!(!src.contains(r#""--agent", "pi""#));
    assert!(src.contains(r#"event?.reason === "prompt""#));
    assert!(src.contains(r#"pi.on("session_stop""#));
    assert!(src.contains(r#"return { decision: "block", reason: d.reason };"#));
    assert!(
        !src.contains(r#"pi.on("agent_before_settle""#),
        "Pi's stop handler replaced"
    );
    // The tools are still registered.
    assert!(src.contains("name: `jg_${name}`"));
    let s = harness::require("omp").unwrap();
    assert_eq!((s.launch_args)(true), ["--yolo"]);
    assert!(
        !(s.launch_args)(false).contains(&"--approve"),
        "omp has no --approve"
    );
    assert_eq!(s.skill_prompt_flag, Some("--append-system-prompt"));
}

#[test]
fn omp_normalize_tools() {
    let i = norm(
        "omp",
        HookEvent::PreTool,
        json!({"tool": "read", "input": {"path": "src/a.rs:10-20"}}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Read), Some("src/a.rs"))
    );
    let i = norm(
        "omp",
        HookEvent::PreTool,
        json!({"tool": "write", "input": {"path": "[src/b.rs#00AA]", "content": "x"}}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Write), Some("src/b.rs"))
    );
    let i = norm(
        "omp",
        HookEvent::PreTool,
        json!({"tool": "edit", "input": {"input": "@@:open src/c.rs\n@@:find\na\n@@:rep\nb\n@@:open src/d.rs\n"}}),
    );
    assert_eq!(i.tool, Some(Tool::Edit));
    assert_eq!(i.file_paths, ["src/c.rs", "src/d.rs"]);
    assert_eq!(i.file_path.as_deref(), Some("src/c.rs"));
    // Hashline input, with the paths omp derived itself.
    let i = norm(
        "omp",
        HookEvent::PreTool,
        json!({"tool": "edit", "input": {"input": "[src/e.rs#1A2B]\nPUT 1.=1:\n+x\n", "path": "src/e.rs", "paths": ["src/e.rs"]}}),
    );
    assert_eq!(i.file_paths, ["src/e.rs"]);
    let i = norm(
        "omp",
        HookEvent::PreTool,
        json!({"tool": "bash", "input": {"command": "cargo test"}}),
    );
    assert_eq!(
        (i.tool, i.command.as_deref()),
        (Some(Tool::Bash), Some("cargo test"))
    );
    let i = norm(
        "omp",
        HookEvent::PreTool,
        json!({"tool": "glob", "input": {"path": "src/**/*.rs"}}),
    );
    assert_eq!(
        (i.tool, i.pattern.as_deref(), i.file_path),
        (Some(Tool::Glob), Some("src/**/*.rs"), None)
    );
    let i = norm(
        "omp",
        HookEvent::PreTool,
        json!({"tool": "grep", "input": {"pattern": "fn", "path": ".env"}}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Grep), Some(".env"))
    );
    let i = norm(
        "omp",
        HookEvent::PostTool,
        json!({"tool": "bash", "input": {"command": "ls"}, "output": "a\nb"}),
    );
    assert_eq!(i.output.as_deref(), Some("a\nb"));
}

#[test]
fn omp_policies_run_on_its_input() {
    let (_d, root) = tmp();
    let v = stdout_json(&run_hook(
        "omp",
        HookEvent::PreTool,
        json!({"tool": "edit", "cwd": root, "input": {"input": "@@:open src/mine/a.rs\n@@:open src/theirs/b.rs\n"}}),
        &root,
    ));
    assert_eq!(v["decision"], "block", "{v}");
    assert!(v["reason"].as_str().unwrap().contains("t9"), "{v}");
    let v = stdout_json(&run_hook(
        "omp",
        HookEvent::Stop,
        json!({"event": "session_stop", "cwd": root, "stop_hook_active": false}),
        &root,
    ));
    assert_eq!(v["decision"], "block", "{v}");
}

#[test]
fn omp_model_args_match_pi() {
    let l = harness::model_launch(
        "omp",
        Path::new("/r"),
        Some("anthropic/claude-opus-5-5"),
        Some(harness::Effort::Xhigh),
    )
    .unwrap();
    assert_eq!(
        l.args,
        [
            "--model",
            "anthropic/claude-opus-5-5",
            "--thinking",
            "xhigh"
        ]
    );
}

// ───────────────────────────── gemini ─────────────────────────────

#[test]
fn gemini_launch_writes_system_settings() {
    let (_d, root, l) = launch("gemini");
    assert!(l.args.is_empty(), "{:?}", l.args);
    let p = PathBuf::from(env_of(&l, "GEMINI_CLI_SYSTEM_SETTINGS_PATH"));
    assert!(
        p.to_str().unwrap().contains("/home/harness/gemini/"),
        "{p:?}"
    );
    assert!(!root.join(".gemini").exists());
    let s = json_file(&p);
    assert_eq!(s["hooksConfig"]["enabled"], true);
    for (event, universal) in [
        ("BeforeTool", "pre_tool"),
        ("AfterTool", "post_tool"),
        ("BeforeAgent", "prompt_submit"),
        ("AfterAgent", "stop"),
        ("SessionStart", "session_start"),
    ] {
        let h = &s["hooks"][event][0]["hooks"][0];
        assert_eq!(
            h["command"],
            format!("{BIN} hook {universal} --agent gemini"),
            "{event}"
        );
        assert_eq!(h["timeout"], 60_000, "{event}: milliseconds");
    }
    assert_eq!(s["hooks"]["BeforeTool"][0]["matcher"], "*");
    let m = &s["mcpServers"]["jonggrang"];
    assert_eq!(
        (m["command"].as_str(), &m["args"]),
        (Some(BIN), &json!(["mcp"]))
    );
    assert_eq!(m["env"]["JG_AGENT"], "${JG_AGENT}");
    assert_eq!(m["trust"], true);
    let spec = harness::require("gemini").unwrap();
    assert_eq!((spec.trust_args.unwrap())(&root), ["--skip-trust"]);
    assert_eq!((spec.launch_args)(true), ["--yolo"]);
}

#[test]
fn gemini_normalize_and_render() {
    let i = norm(
        "gemini",
        HookEvent::PreTool,
        json!({"hook_event_name": "BeforeTool", "session_id": "s1", "cwd": "/w", "tool_name": "run_shell_command", "tool_input": {"command": "rm -rf x", "dir_path": "."}}),
    );
    assert_eq!(
        (i.tool, i.command.as_deref(), i.session_id.as_deref()),
        (Some(Tool::Bash), Some("rm -rf x"), Some("s1"))
    );
    let i = norm(
        "gemini",
        HookEvent::PreTool,
        json!({"tool_name": "replace", "tool_input": {"file_path": "/w/a.rs", "old_string": "a", "new_string": "b"}}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Edit), Some("/w/a.rs"))
    );
    let i = norm(
        "gemini",
        HookEvent::PreTool,
        json!({"tool_name": "write_file", "tool_input": {"file_path": "/w/n.rs", "content": ""}}),
    );
    assert_eq!(i.tool, Some(Tool::Write));
    let i = norm(
        "gemini",
        HookEvent::PreTool,
        json!({"tool_name": "grep_search", "tool_input": {"pattern": "x", "dir_path": "src", "include_pattern": "*.rs"}}),
    );
    assert_eq!(
        (i.tool, i.pattern.as_deref(), i.file_path.as_deref()),
        (Some(Tool::Grep), Some("*.rs"), Some("src"))
    );
    let i = norm(
        "gemini",
        HookEvent::PreTool,
        json!({"tool_name": "read_many_files", "tool_input": {"include": ["a.rs", "b/**"]}}),
    );
    assert_eq!(
        (i.tool, i.file_paths.clone()),
        (
            Some(Tool::Read),
            vec!["a.rs".to_string(), "b/**".to_string()]
        )
    );
    let i = norm(
        "gemini",
        HookEvent::PostTool,
        json!({"tool_name": "run_shell_command", "tool_input": {"command": "ls"}, "tool_response": {"llmContent": "out", "returnDisplay": "out"}}),
    );
    assert_eq!(i.output.as_deref(), Some("out"));
    let i = norm(
        "gemini",
        HookEvent::PromptSubmit,
        json!({"hook_event_name": "BeforeAgent", "prompt": "hi"}),
    );
    assert_eq!(i.prompt.as_deref(), Some("hi"));
    let i = norm(
        "gemini",
        HookEvent::Stop,
        json!({"hook_event_name": "AfterAgent", "prompt": "hi", "stop_hook_active": false}),
    );
    assert_eq!(i.prompt, None);

    let r = |e, d: &HookDecision| stdout_json(&render("gemini", e, d));
    assert_eq!(
        r(HookEvent::PreTool, &block("no")),
        json!({"decision": "deny", "reason": "no"})
    );
    assert_eq!(
        r(HookEvent::Stop, &block("go on")),
        json!({"decision": "deny", "reason": "go on"})
    );
    assert_eq!(
        r(HookEvent::PostTool, &ctx("c"))["hookSpecificOutput"],
        json!({"hookEventName": "AfterTool", "additionalContext": "c"})
    );
    assert_eq!(
        r(HookEvent::SessionStart, &block("why"))["hookSpecificOutput"]["additionalContext"],
        "why"
    );
    assert_eq!(r(HookEvent::PreTool, &ALLOW), json!({}));
}

#[test]
fn gemini_policies_and_effort() {
    let (_d, root) = tmp();
    let f = root.join("src/theirs/x.rs");
    let v = stdout_json(&run_hook(
        "gemini",
        HookEvent::PreTool,
        json!({"cwd": root, "tool_name": "write_file", "tool_input": {"file_path": f, "content": ""}}),
        &root,
    ));
    assert_eq!(v["decision"], "deny", "{v}");
    assert!(v["reason"].as_str().unwrap().contains("t9"), "{v}");

    let l = harness::model_launch(
        "gemini",
        &root,
        Some("gemini-3-pro"),
        Some(harness::Effort::Low),
    )
    .unwrap();
    assert_eq!(l.args, ["--model", "gemini-3-pro"]);
    let p = PathBuf::from(env_of(&l, "GEMINI_CLI_SYSTEM_DEFAULTS_PATH"));
    assert!(
        p.starts_with(root.join(".jonggrang/launch/gemini")),
        "{p:?}"
    );
    let o = &json_file(&p)["modelConfigs"]["customOverrides"];
    assert_eq!(o[0]["match"]["model"], "chat-base-3");
    assert_eq!(
        o[0]["modelConfig"]["generateContentConfig"]["thinkingConfig"]["thinkingLevel"],
        "LOW"
    );
    assert_eq!(
        o[1]["modelConfig"]["generateContentConfig"]["thinkingConfig"]["thinkingBudget"],
        2048
    );
    for e in [harness::Effort::Off, harness::Effort::Max] {
        let err = harness::check_model("gemini", None, Some(e))
            .unwrap_err()
            .to_string();
        assert!(err.contains("minimal, low, medium, high"), "{err}");
    }
}

// ───────────────────────────── qwen ─────────────────────────────

#[test]
fn qwen_launch_settings_and_mcp() {
    let (_d, root, l) = launch("qwen");
    let s = json_file(Path::new(env_of(&l, "QWEN_CODE_SYSTEM_SETTINGS_PATH")));
    for (event, universal) in [
        ("PreToolUse", "pre_tool"),
        ("PostToolUse", "post_tool"),
        ("PostToolUseFailure", "post_tool"),
        ("UserPromptSubmit", "prompt_submit"),
        ("Stop", "stop"),
        ("SessionStart", "session_start"),
    ] {
        let h = &s["hooks"][event][0]["hooks"][0];
        assert_eq!(
            h["command"],
            format!("{BIN} hook {universal} --agent qwen"),
            "{event}"
        );
        assert_eq!(h["timeout"], 60, "{event}: seconds");
    }
    let m = json_file(Path::new(arg_after(&l, "--mcp-config")));
    assert_eq!(m["mcpServers"]["jonggrang"]["args"], json!(["mcp"]));
    assert!(!root.join(".qwen").exists());
    assert_eq!(
        harness::require("qwen").unwrap().skill_prompt_flag,
        Some("--append-system-prompt")
    );
}

#[test]
fn qwen_normalize_render_policies() {
    let i = norm(
        "qwen",
        HookEvent::PreTool,
        json!({"hook_event_name": "PreToolUse", "tool_name": "edit", "tool_input": {"file_path": "/w/a.rs", "old_string": "a", "new_string": "b"}}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Edit), Some("/w/a.rs"))
    );
    let i = norm(
        "qwen",
        HookEvent::PreTool,
        json!({"tool_name": "grep_search", "tool_input": {"pattern": "x", "path": "src", "glob": "*.rs"}}),
    );
    assert_eq!(
        (i.tool, i.pattern.as_deref(), i.file_path.as_deref()),
        (Some(Tool::Grep), Some("*.rs"), Some("src"))
    );
    let i = norm(
        "qwen",
        HookEvent::PreTool,
        json!({"tool_name": "glob", "tool_input": {"pattern": "**/*.rs", "path": "src"}}),
    );
    assert_eq!(
        (i.tool, i.pattern.as_deref()),
        (Some(Tool::Glob), Some("**/*.rs"))
    );
    let i = norm(
        "qwen",
        HookEvent::PostTool,
        json!({"tool_name": "run_shell_command", "tool_input": {"command": "ls"}, "tool_response": {"llmContent": [{"text": "out"}]}}),
    );
    assert_eq!(
        (i.command.as_deref(), i.output.as_deref()),
        (Some("ls"), Some("out"))
    );

    let r = |e, d: &HookDecision| stdout_json(&render("qwen", e, d));
    assert_eq!(
        r(HookEvent::PreTool, &block("no"))["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );
    assert_eq!(
        r(HookEvent::Stop, &block("go")),
        json!({"decision": "block", "reason": "go"})
    );
    assert_eq!(
        r(HookEvent::PromptSubmit, &ctx("m"))["hookSpecificOutput"],
        json!({"hookEventName": "UserPromptSubmit", "additionalContext": "m"})
    );
    assert_eq!(render("qwen", HookEvent::PreTool, &ALLOW).stdout, "");

    let (_d, root) = tmp();
    let v = stdout_json(&run_hook(
        "qwen",
        HookEvent::PreTool,
        json!({"cwd": root, "tool_name": "write_file", "tool_input": {"file_path": root.join("src/theirs/x.rs"), "content": ""}}),
        &root,
    ));
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny", "{v}");
    let v = stdout_json(&run_hook(
        "qwen",
        HookEvent::Stop,
        json!({"cwd": root, "stop_hook_active": false}),
        &root,
    ));
    assert_eq!(v["decision"], "block", "{v}");

    let l = harness::model_launch("qwen", &root, None, Some(harness::Effort::Off)).unwrap();
    let p = env_of(&l, "QWEN_CODE_SYSTEM_DEFAULTS_PATH");
    assert_eq!(json_file(Path::new(p))["model"]["reasoningEffort"], "none");
    assert!(harness::check_model("qwen", None, Some(harness::Effort::Minimal)).is_err());
}

// ───────────────────────────── copilot ─────────────────────────────

#[test]
fn copilot_launch_plugin_mcp_and_instructions() {
    let (_d, root, l) = launch("copilot");
    let plugin = PathBuf::from(arg_after(&l, "--plugin-dir"));
    assert_eq!(json_file(&plugin.join("plugin.json"))["name"], "jonggrang");
    let h = json_file(&plugin.join("hooks.json"));
    assert_eq!(h["version"], 1);
    for (event, universal) in [
        ("PreToolUse", "pre_tool"),
        ("PostToolUse", "post_tool"),
        ("PostToolUseFailure", "post_tool"),
        ("UserPromptSubmit", "prompt_submit"),
        ("Stop", "stop"),
        ("SessionStart", "session_start"),
    ] {
        assert_eq!(
            h["hooks"][event][0]["bash"],
            format!("{BIN} hook {universal} --agent copilot"),
            "{event}"
        );
    }
    let mcp = arg_after(&l, "--additional-mcp-config");
    let m = json_file(Path::new(mcp.strip_prefix('@').expect("@file")));
    let s = &m["mcpServers"]["jonggrang"];
    assert_eq!(
        (s["type"].as_str(), s["command"].as_str()),
        (Some("local"), Some(BIN))
    );
    assert_eq!(s["tools"], json!(["*"]));
    assert_eq!(s["env"]["JG_ROLE"], "${JG_ROLE}");
    let dirs = env_of(&l, "COPILOT_CUSTOM_INSTRUCTIONS_DIRS");
    let md = std::fs::read_to_string(Path::new(dirs.rsplit(',').next().unwrap()).join("AGENTS.md"))
        .unwrap();
    assert!(
        md.contains("jonggrang skill") && md.contains("jonggrang-task_next"),
        "{md}"
    );
    assert!(!root.join(".github").exists());
}

#[test]
fn copilot_normalize_both_payload_formats() {
    // VS Code compatible (PascalCase events, what we register).
    let i = norm(
        "copilot",
        HookEvent::PreTool,
        json!({"hook_event_name": "PreToolUse", "session_id": "s", "cwd": "/w", "tool_name": "Bash", "tool_input": {"command": "git push"}}),
    );
    assert_eq!(
        (i.tool, i.command.as_deref()),
        (Some(Tool::Bash), Some("git push"))
    );
    // camelCase, toolArgs as a JSON string.
    let i = norm(
        "copilot",
        HookEvent::PreTool,
        json!({"sessionId": "s2", "toolName": "create", "toolArgs": "{\"path\":\"/w/n.rs\",\"file_text\":\"x\"}"}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref(), i.session_id.as_deref()),
        (Some(Tool::Write), Some("/w/n.rs"), Some("s2"))
    );
    // apply_patch reported as Edit, patch text as input.
    let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-a\n+b\n*** Add File: src/b.rs\n+b\n*** End Patch\n";
    let i = norm(
        "copilot",
        HookEvent::PreTool,
        json!({"tool_name": "Edit", "tool_input": {"input": patch}}),
    );
    assert_eq!(
        (i.tool, i.file_paths.clone()),
        (
            Some(Tool::Edit),
            vec!["src/a.rs".to_string(), "src/b.rs".to_string()]
        )
    );
    let i = norm(
        "copilot",
        HookEvent::PostTool,
        json!({"tool_name": "Bash", "tool_input": {"command": "ls"}, "tool_result": {"result_type": "success", "text_result_for_llm": "out"}}),
    );
    assert_eq!(i.output.as_deref(), Some("out"));
    let i = norm(
        "copilot",
        HookEvent::PostTool,
        json!({"toolName": "bash", "toolArgs": {"command": "false"}, "error": "exit 1"}),
    );
    assert_eq!(i.output.as_deref(), Some("exit 1"));
}

#[test]
fn copilot_render_and_policies() {
    let r = |e, d: &HookDecision| stdout_json(&render("copilot", e, d));
    assert_eq!(
        r(HookEvent::PreTool, &block("no")),
        json!({"permissionDecision": "deny", "permissionDecisionReason": "no"})
    );
    assert_eq!(
        r(HookEvent::Stop, &block("go")),
        json!({"decision": "block", "reason": "go"})
    );
    assert_eq!(
        r(HookEvent::PostTool, &ctx("c")),
        json!({"additionalContext": "c"})
    );
    assert_eq!(
        r(HookEvent::SessionStart, &ctx("hello")),
        json!({"additionalContext": "hello"})
    );
    for e in [HookEvent::PreTool, HookEvent::Stop] {
        let o = render("copilot", e, &ALLOW);
        assert_eq!(
            (o.stdout.as_str(), o.exit_code),
            ("", 0),
            "a non-zero exit would deny"
        );
    }
    let (_d, root) = tmp();
    let v = stdout_json(&run_hook(
        "copilot",
        HookEvent::PreTool,
        json!({"cwd": root, "tool_name": "Edit", "tool_input": {"path": root.join("src/theirs/a.rs"), "old_str": "a", "new_str": "b"}}),
        &root,
    ));
    assert_eq!(v["permissionDecision"], "deny", "{v}");

    let l =
        harness::model_launch("copilot", &root, Some("gpt-6"), Some(harness::Effort::Off)).unwrap();
    assert_eq!(l.args, ["--model", "gpt-6", "--effort", "none"]);
}

// ───────────────────────────── kimi ─────────────────────────────

#[test]
fn kimi_launch_config_mcp_and_agent_file() {
    let (_d, root, l) = launch("kimi");
    let cfg = PathBuf::from(arg_after(&l, "--config-file"));
    assert!(
        cfg.starts_with(root.join(".jonggrang/launch/kimi")),
        "{cfg:?}: holds a copy of the user's config"
    );
    let toml = std::fs::read_to_string(&cfg).unwrap();
    for (event, universal) in [
        ("PreToolUse", "pre_tool"),
        ("PostToolUseFailure", "post_tool"),
        ("Stop", "stop"),
    ] {
        assert!(
            toml.contains(&format!(
                "[[hooks]]\nevent = \"{event}\"\ncommand = \"{BIN} hook {universal} --agent kimi\""
            )),
            "{toml}"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&cfg).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let mcp: Value = serde_json::from_str(arg_after(&l, "--mcp-config")).unwrap();
    assert_eq!(
        mcp["mcpServers"]["jonggrang"],
        json!({"command": BIN, "args": ["mcp"]})
    );
    let agent = std::fs::read_to_string(arg_after(&l, "--agent-file")).unwrap();
    assert!(
        agent.contains("extend: default")
            && agent.contains("ROLE_ADDITIONAL: \"You are an agent in a jonggrang team"),
        "{agent}"
    );
    assert_eq!(harness::require("kimi").unwrap().skill_prompt_flag, None);
}

#[test]
fn kimi_normalize_render_policies() {
    let i = norm(
        "kimi",
        HookEvent::PreTool,
        json!({"hook_event_name": "PreToolUse", "session_id": "k", "cwd": "/w", "tool_name": "StrReplaceFile", "tool_input": {"path": "src/a.rs", "edit": {"old": "a", "new": "b"}}, "tool_call_id": "c1"}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Edit), Some("src/a.rs"))
    );
    let i = norm(
        "kimi",
        HookEvent::PreTool,
        json!({"tool_name": "Shell", "tool_input": {"command": "make"}}),
    );
    assert_eq!(
        (i.tool, i.command.as_deref()),
        (Some(Tool::Bash), Some("make"))
    );
    let i = norm(
        "kimi",
        HookEvent::PreTool,
        json!({"tool_name": "Glob", "tool_input": {"pattern": "**/*.rs", "directory": "src"}}),
    );
    assert_eq!(
        (i.tool, i.pattern.as_deref(), i.file_path.as_deref()),
        (Some(Tool::Glob), Some("**/*.rs"), Some("src"))
    );
    let i = norm(
        "kimi",
        HookEvent::PostTool,
        json!({"tool_name": "Shell", "tool_input": {"command": "ls"}, "tool_output": "out"}),
    );
    assert_eq!(i.output.as_deref(), Some("out"));

    for e in [HookEvent::PreTool, HookEvent::Stop, HookEvent::PromptSubmit] {
        let v = stdout_json(&render("kimi", e, &block("no")));
        assert_eq!(
            v["hookSpecificOutput"]["permissionDecision"], "deny",
            "{e:?}"
        );
        assert_eq!(
            v["hookSpecificOutput"]["permissionDecisionReason"], "no",
            "{e:?}"
        );
    }
    assert_eq!(
        render("kimi", HookEvent::SessionStart, &ctx("hello")).stdout,
        "hello"
    );
    assert_eq!(render("kimi", HookEvent::PreTool, &ALLOW).stdout, "");

    // Relative paths (kimi's own form) are checked against the lease too.
    let (_d, root) = tmp();
    let v = stdout_json(&run_hook(
        "kimi",
        HookEvent::PreTool,
        json!({"cwd": root, "tool_name": "WriteFile", "tool_input": {"path": "src/theirs/x.rs", "content": ""}}),
        &root,
    ));
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny", "{v}");

    let l =
        harness::model_launch("kimi", &root, Some("kimi-k2"), Some(harness::Effort::Off)).unwrap();
    assert_eq!(l.args, ["--model", "kimi-k2", "--no-thinking"]);
    let l = harness::model_launch("kimi", &root, None, Some(harness::Effort::High)).unwrap();
    assert_eq!(l.args, ["--thinking"]);
    let err = harness::check_model("kimi", None, Some(harness::Effort::Medium))
        .unwrap_err()
        .to_string();
    assert!(err.contains("off, high"), "{err}");
}

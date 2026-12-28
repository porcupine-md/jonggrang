//! Harness adapters B: qodercli, crush, kilo, antigravity (real adapters)
//! and the stubs judged not viable (cursor, devin, hermes, mastracode,
//! grok, letta, amp, goose).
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

const BIN: &str = "/opt/jg/jonggrang";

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

/// `other`'s task t9 leases `src/theirs/**`; `me` runs t1 on `src/mine/**`.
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

/// Launch with a temp config home; returns (launch, shared dir).
fn launch(kind: &str, root: &Path) -> (harness::Launch, PathBuf) {
    let home = root.join("home");
    let l = harness::launch_in(kind, root, Path::new(BIN), &home).unwrap();
    (l, harness::global_dir(&home, kind, Path::new(BIN)))
}

fn model(kind: &str, m: Option<&str>, e: Option<harness::Effort>) -> Result<harness::Launch> {
    harness::model_launch(kind, Path::new("/tmp"), m, e)
}

#[test]
fn viable_adapters_are_available_and_stubs_are_not() {
    for k in ["qodercli", "crush", "kilo", "antigravity"] {
        assert!(harness::KINDS.contains(&k), "{k}");
        assert!(harness::require(k).is_ok(), "{k}");
    }
    for k in [
        "cursor",
        "devin",
        "hermes",
        "mastracode",
        "grok",
        "letta",
        "amp",
        "goose",
    ] {
        assert!(!harness::KINDS.contains(&k), "{k}");
        assert!(harness::require(k).is_err(), "{k}");
    }
}

/// Launch writes only to the shared config dir: nothing in the project.
#[test]
fn launch_writes_only_the_shared_dir() {
    for k in ["qodercli", "crush", "kilo"] {
        let (_d, root) = tmp();
        let (l, dir) = launch(k, &root);
        assert!(!l.files.is_empty(), "{k}");
        for f in &l.files {
            assert!(f.starts_with(&dir), "{k}: {}", f.display());
        }
        let top: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(top, ["home"], "{k}");
        // Project files are never installed for these.
        assert!(install(k, &root, Path::new(BIN)).is_err(), "{k}");
    }
}

// ───────────────────────────── qodercli ─────────────────────────────

#[test]
fn qoder_normalizes_claude_shaped_payloads() {
    let i = norm(
        "qodercli",
        HookEvent::PreTool,
        json!({"hook_event_name":"PreToolUse","session_id":"s1","cwd":"/p",
               "tool_name":"Bash","tool_input":{"command":"cargo test"}}),
    );
    assert_eq!(i.tool, Some(Tool::Bash));
    assert_eq!(i.command.as_deref(), Some("cargo test"));
    assert_eq!(i.session_id.as_deref(), Some("s1"));
    let i = norm(
        "qodercli",
        HookEvent::PreTool,
        json!({"hook_event_name":"PreToolUse","tool_name":"Write",
               "tool_input":{"file_path":"src/a.rs","content":"x"}}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Write), Some("src/a.rs"))
    );
    let i = norm(
        "qodercli",
        HookEvent::PostTool,
        json!({"tool_name":"Edit","tool_input":{"file_path":"b.rs"},"tool_response":{"ok":"done"}}),
    );
    assert_eq!(
        (i.tool, i.output.as_deref()),
        (Some(Tool::Edit), Some("done"))
    );
}

#[test]
fn qoder_denies_an_edit_in_a_foreign_lease() {
    let (_d, root) = tmp();
    let o = run_hook(
        "qodercli",
        HookEvent::PreTool,
        json!({"hook_event_name":"PreToolUse","cwd":root,"tool_name":"Edit",
               "tool_input":{"file_path":"src/theirs/x.rs","old_string":"a","new_string":"b"}}),
        &root,
    );
    let v: Value = serde_json::from_str(&o.stdout).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");
    assert!(
        v["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .contains("t9"),
        "{v}"
    );
    // Own lease: allowed, nothing printed.
    let o = run_hook(
        "qodercli",
        HookEvent::PreTool,
        json!({"cwd":root,"tool_name":"Write","tool_input":{"file_path":"src/mine/x.rs","content":""}}),
        &root,
    );
    assert_eq!(o.stdout, "");
}

#[test]
fn qoder_launch_passes_settings_and_mcp_config() {
    let (_d, root) = tmp();
    let (l, dir) = launch("qodercli", &root);
    let s = dir.join("settings.json");
    let m = dir.join("mcp.json");
    assert_eq!(
        l.args,
        [
            "--settings",
            s.to_str().unwrap(),
            "--mcp-config",
            m.to_str().unwrap()
        ]
    );
    let settings = json_file(&s);
    let pre = &settings["hooks"]["PreToolUse"][0];
    assert_eq!(pre["matcher"], "*");
    assert_eq!(
        pre["hooks"][0]["command"],
        format!("{BIN} hook pre_tool --agent qodercli")
    );
    for e in [
        "PostToolUse",
        "PostToolUseFailure",
        "UserPromptSubmit",
        "Stop",
        "SessionStart",
    ] {
        assert!(settings["hooks"][e].is_array(), "{e}");
    }
    assert_eq!(
        json_file(&m)["mcpServers"]["jonggrang"],
        json!({"command": BIN, "args": ["mcp"]})
    );
}

#[test]
fn qoder_model_and_effort_flags() {
    let l = model("qodercli", Some("ultimate"), Some(harness::Effort::Xhigh)).unwrap();
    assert_eq!(
        l.args,
        ["--model", "ultimate", "--reasoning-effort", "xhigh"]
    );
    assert!(model("qodercli", None, Some(harness::Effort::Minimal)).is_err());
}

// ───────────────────────────── crush ─────────────────────────────

#[test]
fn crush_normalizes_its_payloads() {
    let i = norm(
        "crush",
        HookEvent::PreTool,
        json!({"event":"PreToolUse","hook_event_name":"PreToolUse","session_id":"313909e",
               "cwd":"/p","tool_name":"bash","tool_input":{"command":"rm -rf /"},"tool_use_id":"call_01"}),
    );
    assert_eq!(
        (i.tool, i.command.as_deref()),
        (Some(Tool::Bash), Some("rm -rf /"))
    );
    let i = norm(
        "crush",
        HookEvent::PreTool,
        json!({"tool_name":"edit","tool_input":{"file_path":"src/a.rs","old_string":"a","new_string":"b"}}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Edit), Some("src/a.rs"))
    );
    let i = norm(
        "crush",
        HookEvent::PreTool,
        json!({"tool_name":"write","tool_input":{"file_path":"n.rs","content":""}}),
    );
    assert_eq!(i.tool, Some(Tool::Write));
    let i = norm(
        "crush",
        HookEvent::PreTool,
        json!({"tool_name":"view","tool_input":{"file_path":"r.rs"}}),
    );
    assert_eq!(i.tool, Some(Tool::Read));
}

#[test]
fn crush_denies_with_its_json_and_says_nothing_otherwise() {
    let (_d, root) = tmp();
    let o = run_hook(
        "crush",
        HookEvent::PreTool,
        json!({"hook_event_name":"PreToolUse","cwd":root,"tool_name":"write",
               "tool_input":{"file_path":"src/theirs/x.rs","content":""}}),
        &root,
    );
    assert_eq!(o.exit_code, 0);
    let v: Value = serde_json::from_str(&o.stdout).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["decision"], "deny");
    assert!(v["reason"].as_str().unwrap().contains("t9"), "{v}");
    let o = run_hook(
        "crush",
        HookEvent::PreTool,
        json!({"cwd":root,"tool_name":"edit","tool_input":{"file_path":"src/mine/x.rs"}}),
        &root,
    );
    let v: Value = serde_json::from_str(&o.stdout).unwrap();
    assert_eq!(v, json!({"version": 1}), "no opinion: never pre-approves");
}

#[test]
fn crush_launch_moves_the_global_config_and_keeps_the_users() {
    let (_d, root) = tmp();
    let (l, dir) = launch("crush", &root);
    assert_eq!(
        l.env,
        [("CRUSH_GLOBAL_CONFIG".to_string(), dir.display().to_string())]
    );
    let rc = std::fs::read_to_string(dir.join("crushrc")).unwrap();
    assert!(rc.starts_with("# jonggrang — crush config."), "{rc}");
    // The user's own global crushrc is sourced before ours.
    let src = rc
        .find("source \"$jg_user_rc\"")
        .expect("sources the user's crushrc");
    let hook = rc.find("hook add PreToolUse").expect("pre-tool hook");
    assert!(src < hook);
    assert!(rc.contains(&format!(
        "hook add PreToolUse --name jonggrang-pre_tool --matcher '.*' --command '{BIN} hook pre_tool --agent crush' --timeout 60"
    )), "{rc}");
    assert!(
        rc.contains("hook add TurnEnd --name jonggrang-stop --command"),
        "{rc}"
    );
    assert!(
        rc.contains("hook add TurnStart --name jonggrang-prompt_submit --command"),
        "{rc}"
    );
    assert!(
        rc.contains(&format!("mcp add jonggrang --command '{BIN}' --args mcp")),
        "{rc}"
    );
    // Crush cannot take a model at launch.
    assert!(model("crush", Some("x"), None).is_err());
    assert_eq!(
        model("crush", None, None).unwrap(),
        harness::Launch::default()
    );
}

// ───────────────────────────── kilo ─────────────────────────────

#[test]
fn kilo_normalizes_the_plugin_payload() {
    let i = norm(
        "kilo",
        HookEvent::PreTool,
        json!({"event":"tool.execute.before","tool":"bash","input":{"command":"ls"},"session_id":"s"}),
    );
    assert_eq!(
        (i.tool, i.command.as_deref()),
        (Some(Tool::Bash), Some("ls"))
    );
    let i = norm(
        "kilo",
        HookEvent::PreTool,
        json!({"tool":"edit","input":{"filePath":"src/a.rs","oldString":"a","newString":"b"}}),
    );
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Edit), Some("src/a.rs"))
    );
    let i = norm(
        "kilo",
        HookEvent::PreTool,
        json!({"tool":"patch","input":{"patchText":"*** Begin Patch\n*** Update File: a.rs\n*** Add File: b.rs\n*** End Patch\n"}}),
    );
    assert_eq!(i.tool, Some(Tool::Edit));
    assert_eq!(i.file_paths, ["a.rs", "b.rs"]);
}

#[test]
fn kilo_block_is_the_serialized_decision() {
    let (_d, root) = tmp();
    let o = run_hook(
        "kilo",
        HookEvent::PreTool,
        json!({"tool":"write","input":{"filePath":"src/theirs/x.rs","content":""},"cwd":root}),
        &root,
    );
    let v: Value = serde_json::from_str(&o.stdout).unwrap();
    assert_eq!(v["decision"], "block");
    assert!(v["reason"].as_str().unwrap().contains("t9"), "{v}");
}

#[test]
fn kilo_launch_points_at_plugin_dir_and_mcp_config() {
    let (_d, root) = tmp();
    let (l, dir) = launch("kilo", &root);
    let cfg = dir.join("kilo.json");
    assert_eq!(
        l.env,
        [
            ("KILO_CONFIG_DIR".to_string(), dir.display().to_string()),
            ("KILO_CONFIG".to_string(), cfg.display().to_string()),
        ]
    );
    let plugin = std::fs::read_to_string(dir.join("plugin/jonggrang.js")).unwrap();
    assert!(plugin.starts_with("// jonggrang — kilo plugin."));
    assert!(plugin.contains(&format!("const BIN = \"{BIN}\";")));
    assert!(!plugin.contains("__JONGGRANG_BIN__"));
    assert!(plugin.contains("\"--agent\", \"kilo\""));
    for h in [
        "\"tool.execute.before\"",
        "\"tool.execute.after\"",
        "\"chat.message\"",
        "session.idle",
    ] {
        assert!(plugin.contains(h), "{h}");
    }
    let c = json_file(&cfg);
    assert_eq!(c["mcp"]["jonggrang"]["type"], "local");
    assert_eq!(c["mcp"]["jonggrang"]["command"], json!([BIN, "mcp"]));
    assert_eq!(
        c["mcp"]["jonggrang"]["environment"]["JG_AGENT"],
        "{env:JG_AGENT}"
    );
}

#[test]
fn kilo_model_flag_and_no_effort() {
    assert_eq!(
        model("kilo", Some("anthropic/claude-sonnet-4"), None)
            .unwrap()
            .args,
        ["-m", "anthropic/claude-sonnet-4"]
    );
    assert!(model("kilo", Some("sonnet"), None).is_err());
    assert!(model("kilo", None, Some(harness::Effort::High)).is_err());
}

// ───────────────────────────── antigravity ─────────────────────────────

#[test]
fn agy_normalizes_camel_case_payloads() {
    let i = norm(
        "antigravity",
        HookEvent::PreTool,
        json!({"conversationId":"c1","cwd":"/p","hookEventName":"PreToolUse","stepIdx":3,
               "toolCall":{"id":"x","name":"run_command",
                           "args":{"CommandLine":"cargo test","WaitMsBeforeAsync":500}}}),
    );
    assert_eq!(i.tool, Some(Tool::Bash));
    assert_eq!(i.command.as_deref(), Some("cargo test"));
    assert_eq!(i.session_id.as_deref(), Some("c1"));
    assert_eq!(i.cwd.as_deref(), Some("/p"));
    for (name, args, tool) in [
        (
            "write_file",
            json!({"Path":"/p/a.rs","Content":"x"}),
            Tool::Write,
        ),
        (
            "edit_file",
            json!({"Path":"/p/a.rs","Target":"a","Replacement":"b"}),
            Tool::Edit,
        ),
        ("read_file", json!({"Path":"/p/a.rs"}), Tool::Read),
        (
            "replace_file_content",
            json!({"TargetFile":"/p/a.rs"}),
            Tool::Edit,
        ),
    ] {
        let i = norm(
            "antigravity",
            HookEvent::PreTool,
            json!({"hookEventName":"PreToolUse","toolCall":{"id":"x","name":name,"args":args}}),
        );
        assert_eq!(i.tool, Some(tool), "{name}");
        assert_eq!(i.file_path.as_deref(), Some("/p/a.rs"), "{name}");
    }
    // MCP calls read as `mcp__<server>__<tool>` (lazy and eager forms).
    let i = norm(
        "antigravity",
        HookEvent::PreTool,
        json!({"toolCall":{"id":"x","name":"call_mcp_tool",
               "args":{"ServerName":"local-gh","ToolName":"echo","Arguments":{}}}}),
    );
    assert_eq!(i.tool, Some(Tool::Other("mcp__local-gh__echo".into())));
    let i = norm(
        "antigravity",
        HookEvent::PreTool,
        json!({"toolCall":{"id":"x","name":"mcp_jonggrang_task_next","args":{}}}),
    );
    assert_eq!(
        i.tool,
        Some(Tool::Other("mcp__jonggrang__task_next".into()))
    );
    let i = norm(
        "antigravity",
        HookEvent::PreTool,
        json!({"toolCall":{"id":"x","name":"read_resource",
               "args":{"ServerName":"local-gh","Uri":"x://y"}}}),
    );
    assert_eq!(
        i.tool,
        Some(Tool::Other("mcp__local-gh__read_resource".into()))
    );
    // Post tool: result and error are the output.
    let i = norm(
        "antigravity",
        HookEvent::PostTool,
        json!({"hookEventName":"PostToolUse","toolCall":{"id":"x","name":"run_command",
               "args":{"CommandLine":"ls"}},"result":"a\nb","error":""}),
    );
    assert_eq!(i.output.as_deref(), Some("a\nb"));
    // PreInvocation: the prompt only on the turn's first invocation.
    let i = norm(
        "antigravity",
        HookEvent::PromptSubmit,
        json!({"hookEventName":"PreInvocation","invocationNum":0,"lastUserInput":"go"}),
    );
    assert_eq!(i.prompt.as_deref(), Some("go"));
    let i = norm(
        "antigravity",
        HookEvent::PromptSubmit,
        json!({"hookEventName":"PreInvocation","invocationNum":2,"lastUserInput":"go"}),
    );
    assert_eq!(i.prompt, None);
}

#[test]
fn agy_denies_a_leased_write_with_decision_deny() {
    let (_d, root) = tmp();
    let o = run_hook(
        "antigravity",
        HookEvent::PreTool,
        json!({"hookEventName":"PreToolUse","cwd":root.display().to_string(),
               "toolCall":{"id":"x","name":"write_file",
                           "args":{"Path":root.join("src/theirs/a.rs").display().to_string(),
                                   "Content":"x"}}}),
        &root,
    );
    assert_eq!(o.exit_code, 0);
    let v: Value = serde_json::from_str(&o.stdout).unwrap();
    assert_eq!(v["decision"], "deny", "{}", o.stdout);
    assert!(v["reason"].as_str().unwrap().contains("t9"), "{}", o.stdout);
    // An own path passes: an empty object.
    let o = run_hook(
        "antigravity",
        HookEvent::PreTool,
        json!({"hookEventName":"PreToolUse","cwd":root.display().to_string(),
               "toolCall":{"id":"x","name":"write_file",
                           "args":{"Path":root.join("src/mine/a.rs").display().to_string(),
                                   "Content":"x"}}}),
        &root,
    );
    assert_eq!(o.stdout, "{}");
}

#[test]
fn agy_renders_context_stop_and_post_tool_answers() {
    let ctx = HookDecision::Allow {
        context: Some("hello".into()),
    };
    let block = HookDecision::Block {
        reason: "finish t1".into(),
    };
    let v = |o: HookOutput| serde_json::from_str::<Value>(&o.stdout).unwrap();
    let inject = json!({"injectSteps":[{"systemMessage":{"systemMessage":"hello"}}]});
    assert_eq!(
        v(harness::render(
            "antigravity",
            HookEvent::SessionStart,
            &ctx
        )),
        inject
    );
    assert_eq!(
        v(harness::render(
            "antigravity",
            HookEvent::PromptSubmit,
            &ctx
        )),
        inject
    );
    assert_eq!(
        v(harness::render("antigravity", HookEvent::Stop, &block)),
        json!({"decision":"continue","reason":"finish t1"})
    );
    // Post tool: the context joins the tool's result.
    let mut o = harness::render("antigravity", HookEvent::PostTool, &ctx);
    harness::retarget(
        "antigravity",
        &mut o,
        &json!({"hookEventName":"PostToolUse","result":"out"}),
    );
    assert_eq!(v(o), json!({"overwriteResult":"out\n\nhello"}));
    // A stop that already continued once is let through.
    let mut o = harness::render("antigravity", HookEvent::Stop, &block);
    harness::retarget(
        "antigravity",
        &mut o,
        &json!({"hookEventName":"Stop","continuationActive":true}),
    );
    assert_eq!(o.stdout, "{}");
    let allow = HookDecision::Allow { context: None };
    for e in [HookEvent::PreTool, HookEvent::PostTool, HookEvent::Stop] {
        assert_eq!(harness::render("antigravity", e, &allow).stdout, "{}");
    }
}

#[test]
fn agy_launch_writes_dot_agents_and_keeps_user_entries() {
    let (_d, root) = tmp();
    let agents = root.join(".agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(
        agents.join("hooks.json"),
        r#"{"my-linter":{"PostToolUse":[{"matcher":"run_command","hooks":[{"command":"node lint.js"}]}]},
            "jonggrang":{"enabled":true,"Stop":[{"command":"/old/jonggrang hook stop --agent antigravity"}]}}"#,
    )
    .unwrap();
    std::fs::write(
        agents.join("mcp_config.json"),
        r#"{"mcpServers":{"mine":{"command":"my-server"},"local-stale":{"command":"x"}}}"#,
    )
    .unwrap();
    let (l, _) = launch("antigravity", &root);
    assert_eq!(l.args, Vec::<String>::new());
    assert_eq!(
        l.files,
        [agents.join("hooks.json"), agents.join("mcp_config.json")]
    );
    let h = json_file(&agents.join("hooks.json"));
    assert_eq!(h["my-linter"]["PostToolUse"][0]["matcher"], "run_command");
    let ours = &h["jonggrang"];
    assert_eq!(ours["enabled"], true);
    assert_eq!(
        ours["PreToolUse"][0]["hooks"][0]["command"],
        format!("{BIN} hook pre_tool --agent antigravity")
    );
    assert_eq!(ours["PreToolUse"][0]["matcher"], ".*");
    assert_eq!(
        ours["Stop"][0]["command"],
        format!("{BIN} hook stop --agent antigravity")
    );
    assert_eq!(
        ours["PreInvocation"][0]["command"],
        format!("{BIN} hook prompt_submit --agent antigravity")
    );
    assert_eq!(
        ours["SessionStart"][0]["command"],
        format!("{BIN} hook session_start --agent antigravity")
    );
    let m = json_file(&agents.join("mcp_config.json"));
    assert_eq!(m["mcpServers"]["mine"]["command"], "my-server");
    assert_eq!(m["mcpServers"]["jonggrang"]["command"], BIN);
    assert_eq!(m["mcpServers"]["jonggrang"]["args"], json!(["mcp"]));
    // Forwarded local servers: exactly the current set.
    let names = vec!["gh".to_string()];
    let lm = harness::LocalMcp {
        names: &names,
        session: "s1",
        bin: Path::new(BIN),
    };
    harness::sync_project_local_mcp("antigravity", &root, Some(&lm)).unwrap();
    let m = json_file(&agents.join("mcp_config.json"));
    assert!(m["mcpServers"].get("local-stale").is_none());
    assert_eq!(
        m["mcpServers"]["local-gh"]["args"],
        json!(["mcp-proxy", "gh", "--session", "s1"])
    );
    harness::sync_project_local_mcp("antigravity", &root, None).unwrap();
    let m = json_file(&agents.join("mcp_config.json"));
    assert!(m["mcpServers"].get("local-gh").is_none());
    assert!(m["mcpServers"]["jonggrang"].is_object());
    // Other kinds: nothing in the project.
    assert!(harness::sync_project_local_mcp("claude", &root, Some(&lm))
        .unwrap()
        .is_empty());
}

#[test]
fn agy_files_are_not_written_at_init_nor_migrated_away() {
    assert!(!harness::needs_project_files("antigravity"));
    let (_d, root) = tmp();
    launch("antigravity", &root);
    assert!(harness::migrate(&root).unwrap().is_empty());
    assert!(root.join(".agents/hooks.json").exists());
    assert!(harness::integration("antigravity", &root).starts_with("project files"));
}

#[test]
fn agy_launch_creates_dot_agents_from_nothing() {
    let (_d, root) = tmp();
    launch("antigravity", &root);
    let m = json_file(&root.join(".agents/mcp_config.json"));
    assert_eq!(m["mcpServers"].as_object().unwrap().len(), 1);
    let h = json_file(&root.join(".agents/hooks.json"));
    assert_eq!(h.as_object().unwrap().len(), 1);
}

#[test]
fn agy_model_effort_and_trust() {
    let l = model(
        "antigravity",
        Some("gemini-helium"),
        Some(harness::Effort::High),
    )
    .unwrap();
    assert_eq!(l.args, ["--model", "gemini-helium", "--effort", "high"]);
    assert!(model("antigravity", None, Some(harness::Effort::Off)).is_err());
    let s = harness::get("antigravity").unwrap();
    assert_eq!((s.launch_args)(true), ["--dangerously-skip-permissions"]);
    assert!((s.launch_args)(false).is_empty());
    let t = (s.trust_args.unwrap())(Path::new("/p/x"));
    assert_eq!(t[0], "--settings");
    let v: Value = serde_json::from_str(&t[1]).unwrap();
    assert_eq!(v, json!({"trustedWorkspaces": ["/p/x"]}));
}

#[test]
fn agy_uninstall_takes_out_only_our_entries() {
    let (_d, root) = tmp();
    let uninstall = harness::get("antigravity").unwrap().uninstall;
    // Only ours: files and `.agents/` go.
    launch("antigravity", &root);
    assert_eq!(uninstall(&root).unwrap().len(), 2);
    assert!(!root.join(".agents").exists());
    // Beside the user's: theirs stay.
    let agents = root.join(".agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(agents.join("hooks.json"), r#"{"mine":{"Stop":[]}}"#).unwrap();
    std::fs::write(
        agents.join("mcp_config.json"),
        r#"{"mcpServers":{"mine":{"command":"m"}}}"#,
    )
    .unwrap();
    launch("antigravity", &root);
    uninstall(&root).unwrap();
    assert_eq!(
        json_file(&agents.join("hooks.json")),
        json!({"mine":{"Stop":[]}})
    );
    assert_eq!(
        json_file(&agents.join("mcp_config.json")),
        json!({"mcpServers":{"mine":{"command":"m"}}})
    );
}

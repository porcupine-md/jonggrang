//! Codex harness: install (hooks.json + config.toml), normalize (sample
//! payloads in tests/fakes/codex_*.json), render, and the policies running
//! on Codex input end to end.
mod fakes;

use fakes::{task, FakeInbox, FakeLedger};
use jg_hook::*;
use jg_proto::*;
use serde_json::{json, Value};
use std::path::Path;

fn fixture(name: &str, cwd: &Path) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fakes")
        .join(name);
    std::fs::read_to_string(&p)
        .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
        .replace("__CWD__", &cwd.display().to_string())
}

fn tmp() -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = std::fs::canonicalize(d.path()).unwrap();
    (d, p)
}

fn norm(event: HookEvent, name: &str, cwd: &Path) -> HookInput {
    normalize("codex", event, &fixture(name, cwd)).unwrap()
}

#[test]
fn codex_is_an_available_mcp_harness() {
    assert!(harness::KINDS.contains(&"codex"));
    let s = harness::require("codex").unwrap();
    assert_eq!(s.tools.prefix(), "mcp__jonggrang__");
    assert!(s.tools.via_mcp());
    assert!(s.skill_note.contains("mcp__jonggrang__"));
    let yolo = (s.launch_args)(true);
    assert!(
        yolo.contains(&"--dangerously-bypass-approvals-and-sandbox"),
        "{yolo:?}"
    );
    let ask = (s.launch_args)(false);
    assert!(
        !ask.contains(&"--dangerously-bypass-approvals-and-sandbox"),
        "{ask:?}"
    );
    assert!(
        ask.windows(2)
            .any(|w| w == ["--ask-for-approval", "on-request"]),
        "{ask:?}"
    );
    // Our hooks must run without an interactive `/hooks` review either way.
    for a in [yolo, ask] {
        assert!(a.contains(&"--dangerously-bypass-hook-trust"), "{a:?}");
    }
}

// ───────────────────────── normalize ─────────────────────────

#[test]
fn codex_normalize_bash_and_exec_argv() {
    let (_d, root) = tmp();
    let i = norm(HookEvent::PreTool, "codex_pre_bash.json", &root);
    assert_eq!(i.kind, "codex");
    assert_eq!(i.tool, Some(Tool::Bash));
    assert_eq!(i.command.as_deref(), Some("cargo test -p jg-hook"));
    assert_eq!(i.cwd.as_deref(), Some(root.to_str().unwrap()));
    assert_eq!(i.session_id.as_deref(), Some("019b-codex-session"));
    assert_eq!(i.file_path, None);
    // The raw payload keeps tool_use_id: it pairs pre/post bash snapshots.
    assert_eq!(i.raw["tool_use_id"], "call_bash_1");

    let i = norm(HookEvent::PreTool, "codex_pre_exec_argv.json", &root);
    assert_eq!(i.tool, Some(Tool::Bash));
    assert_eq!(i.command.as_deref(), Some("cat .env"));
}

#[test]
fn codex_normalize_apply_patch_single_file_is_an_edit() {
    let (_d, root) = tmp();
    let i = norm(HookEvent::PreTool, "codex_pre_apply_patch_one.json", &root);
    assert_eq!(i.tool, Some(Tool::Edit));
    assert_eq!(i.file_path.as_deref(), Some("src/b/x.rs"));
    assert_eq!(i.file_paths, ["src/b/x.rs"]);
    assert_eq!(i.command, None);

    // A one-file Add is a Write.
    let raw = json!({"tool_name": "apply_patch", "tool_input": {"command":
        "*** Begin Patch\n*** Add File: notes/a.txt\n+hi\n*** End Patch"}});
    let i = normalize("codex", HookEvent::PreTool, &raw.to_string()).unwrap();
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Write), Some("notes/a.txt"))
    );
}

#[test]
fn codex_normalize_apply_patch_many_files_names_every_path() {
    let (_d, root) = tmp();
    let i = norm(HookEvent::PreTool, "codex_pre_apply_patch_many.json", &root);
    // An edit, not a shell command: the guards run before it does.
    assert_eq!(i.tool, Some(Tool::Edit));
    assert_eq!(
        i.file_paths,
        [
            "src/a/new file.rs",
            "src/a/lib.rs",
            "src/a/core.rs",
            "src/a/gone.rs"
        ]
    );
    assert_eq!(i.file_path.as_deref(), Some("src/a/new file.rs"));
    assert_eq!(i.command, None);
}

#[test]
fn codex_normalize_shell_heredoc_patch_and_other_tools() {
    let raw = json!({"tool_name": "Bash", "tool_input": {"command":
        "apply_patch <<'EOF'\n*** Begin Patch\n*** Delete File: old.rs\n*** End Patch\nEOF"}});
    let i = normalize("codex", HookEvent::PreTool, &raw.to_string()).unwrap();
    // Still a shell command (Bash guards), with the patched files listed.
    assert_eq!(i.tool, Some(Tool::Bash));
    assert!(i
        .command
        .as_deref()
        .unwrap()
        .starts_with("apply_patch <<'EOF'"));
    assert_eq!(
        (i.file_path, i.file_paths),
        (None, vec!["old.rs".to_string()])
    );

    let raw = json!({"tool_name": "mcp__jonggrang__task_next", "tool_input": {}});
    let i = normalize("codex", HookEvent::PreTool, &raw.to_string()).unwrap();
    assert_eq!(
        i.tool,
        Some(Tool::Other("mcp__jonggrang__task_next".into()))
    );

    let raw = json!({"tool_name": "spawn_agent", "tool_input": {"message": "x"}});
    let i = normalize("codex", HookEvent::PreTool, &raw.to_string()).unwrap();
    assert_eq!(i.tool, Some(Tool::Spawn));
}

#[test]
fn codex_normalize_post_prompt_stop_session() {
    let (_d, root) = tmp();
    let i = norm(HookEvent::PostTool, "codex_post_bash.json", &root);
    assert_eq!(i.tool, Some(Tool::Bash));
    let out = i.output.unwrap();
    assert!(out.contains("Cargo.toml\nsrc"), "{out}");

    let i = norm(HookEvent::PromptSubmit, "codex_prompt.json", &root);
    assert_eq!(
        i.prompt.as_deref(),
        Some("Call task_next and start working.")
    );
    assert_eq!(i.tool, None);

    let i = norm(HookEvent::Stop, "codex_stop.json", &root);
    assert_eq!(i.raw["stop_hook_active"], false);

    let i = norm(HookEvent::SessionStart, "codex_session_start.json", &root);
    assert_eq!((i.tool, i.prompt), (None, None));
    // Empty stdin is a valid (empty) payload.
    assert!(normalize("codex", HookEvent::Stop, "").is_ok());
}

// ───────────────────────── render ─────────────────────────

fn rendered(event: HookEvent, d: HookDecision) -> Option<Value> {
    let o = render("codex", event, &d);
    assert_eq!((o.exit_code, o.stderr.as_str()), (0, ""));
    (!o.stdout.is_empty()).then(|| serde_json::from_str(&o.stdout).unwrap())
}

fn block(r: &str) -> HookDecision {
    HookDecision::Block { reason: r.into() }
}

fn allow(c: Option<&str>) -> HookDecision {
    HookDecision::Allow {
        context: c.map(Into::into),
    }
}

#[test]
fn codex_render_matches_codex_hook_output() {
    assert_eq!(
        rendered(HookEvent::PreTool, block("LEASE GUARD: no")),
        Some(json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": "LEASE GUARD: no",
        }}))
    );
    for ev in [
        HookEvent::PostTool,
        HookEvent::PromptSubmit,
        HookEvent::Stop,
    ] {
        assert_eq!(
            rendered(ev, block("r")),
            Some(json!({"decision": "block", "reason": "r"})),
            "{ev:?}"
        );
    }
    assert_eq!(
        rendered(HookEvent::SessionStart, block("why")),
        Some(
            json!({"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": "why"}})
        )
    );
    for (ev, name) in [
        (HookEvent::PreTool, "PreToolUse"),
        (HookEvent::PostTool, "PostToolUse"),
        (HookEvent::PromptSubmit, "UserPromptSubmit"),
        (HookEvent::SessionStart, "SessionStart"),
    ] {
        assert_eq!(
            rendered(ev, allow(Some("ctx"))),
            Some(
                json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": "ctx"}})
            ),
            "{ev:?}"
        );
        assert_eq!(rendered(ev, allow(None)), None, "{ev:?}");
    }
    // Stop takes JSON or nothing (plain text is invalid): allow is empty.
    assert_eq!(rendered(HookEvent::Stop, allow(Some("ctx"))), None);
}

// ───────────────────────── install ─────────────────────────

#[test]
fn codex_install_writes_hooks_and_mcp_and_is_idempotent() {
    let (_d, root) = tmp();
    let dir = root.join(".codex");
    std::fs::create_dir_all(&dir).unwrap();
    // A user's own hook and config survive.
    std::fs::write(
        dir.join("hooks.json"),
        r#"{"description":"mine","hooks":{"PreToolUse":[{"matcher":"^Bash$","hooks":[{"type":"command","command":"./check.sh"}]}]}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("config.toml"), "model = \"gpt-5-codex\"\n").unwrap();

    let bin = Path::new("/opt/jg bin/jonggrang");
    let files = install("codex", &root, bin).unwrap();
    assert_eq!(files, [dir.join("hooks.json"), dir.join("config.toml")]);
    let first_hooks = std::fs::read_to_string(dir.join("hooks.json")).unwrap();
    let first_cfg = std::fs::read_to_string(dir.join("config.toml")).unwrap();

    let v: Value = serde_json::from_str(&first_hooks).unwrap();
    assert_eq!(v["description"], "mine");
    let pre = v["hooks"]["PreToolUse"].as_array().unwrap();
    assert_eq!(pre.len(), 2, "user group kept, ours added: {pre:?}");
    assert_eq!(pre[0]["hooks"][0]["command"], "./check.sh");
    for (event, universal, matcher) in [
        ("PreToolUse", "pre_tool", Some("*")),
        ("PostToolUse", "post_tool", Some("*")),
        ("UserPromptSubmit", "prompt_submit", None),
        ("Stop", "stop", None),
        ("SessionStart", "session_start", None),
    ] {
        let groups = v["hooks"][event]
            .as_array()
            .unwrap_or_else(|| panic!("{event}"));
        let ours = groups.last().unwrap();
        assert_eq!(ours["matcher"].as_str(), matcher, "{event}");
        let h = &ours["hooks"][0];
        assert_eq!(h["type"], "command");
        assert_eq!(
            h["command"],
            format!("\"/opt/jg bin/jonggrang\" hook {universal} --agent codex"),
            "{event}"
        );
        assert!(h["timeout"].is_u64());
    }

    assert!(
        first_cfg.starts_with("model = \"gpt-5-codex\"\n"),
        "{first_cfg}"
    );
    assert!(
        first_cfg.contains(
            "[mcp_servers.jonggrang]\ncommand = \"/opt/jg bin/jonggrang\"\nargs = [\"mcp\"]\n"
        ),
        "{first_cfg}"
    );
    for k in ["JG_AGENT", "JG_ROLE", "JG_KIND", "JG_ROOT"] {
        assert!(
            first_cfg.contains(&format!("\"{k}\"")),
            "env_vars must pass {k}: {first_cfg}"
        );
    }
    assert!(first_cfg.contains("tool_timeout_sec = "), "{first_cfg}");

    // Idempotent.
    install("codex", &root, bin).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("hooks.json")).unwrap(),
        first_hooks
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("config.toml")).unwrap(),
        first_cfg
    );

    // A different binary replaces ours instead of adding a second entry.
    install("codex", &root, Path::new("jonggrang")).unwrap();
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("hooks.json")).unwrap()).unwrap();
    let pre = v["hooks"]["PreToolUse"].as_array().unwrap();
    assert_eq!(pre.len(), 2);
    assert_eq!(
        pre[1]["hooks"][0]["command"],
        "jonggrang hook pre_tool --agent codex"
    );
    let cfg = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    assert_eq!(cfg.matches("[mcp_servers.jonggrang]").count(), 1, "{cfg}");
    assert!(cfg.contains("command = \"jonggrang\""), "{cfg}");
}

// ───────────────────────── policies on Codex input ─────────────────────────

fn ident(agent: &str, root: &Path) -> Identity {
    Identity {
        agent: Some(agent.into()),
        role: Some(Role::Worker),
        root: root.to_path_buf(),
    }
}

#[test]
fn codex_patch_into_another_tasks_lease_is_denied() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root)
        .with_task(task("t1", Some("w1"), TaskStatus::Running, &["src/a/**"]))
        .with_task(task("t2", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    let out = run(
        "codex",
        HookEvent::PreTool,
        &fixture("codex_pre_apply_patch_one.json", &root),
        &ident("w1", &root),
        &l,
        &FakeInbox::default(),
    );
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    let h = &v["hookSpecificOutput"];
    assert_eq!(h["permissionDecision"], "deny");
    let r = h["permissionDecisionReason"].as_str().unwrap();
    assert!(r.contains("src/b/x.rs") && r.contains("t2"), "{r}");
}

#[test]
fn codex_patch_touching_a_free_and_a_foreign_file_is_denied_before_running() {
    let (_d, root) = tmp();
    // The fixture patches src/a/{new file,lib,core,gone}.rs; w1 owns none of
    // them, src/a/core.rs (the move target) is t2's.
    let l = FakeLedger::new(&root)
        .with_task(task("t1", Some("w1"), TaskStatus::Running, &["docs/**"]))
        .with_task(task(
            "t2",
            Some("w2"),
            TaskStatus::Running,
            &["src/a/core.rs"],
        ));
    let out = run(
        "codex",
        HookEvent::PreTool,
        &fixture("codex_pre_apply_patch_many.json", &root),
        &ident("w1", &root),
        &l,
        &FakeInbox::default(),
    );
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    let h = &v["hookSpecificOutput"];
    assert_eq!(h["permissionDecision"], "deny", "{v}");
    let r = h["permissionDecisionReason"].as_str().unwrap();
    assert!(r.contains("'src/a/core.rs'") && r.contains("t2"), "{r}");
    // Nothing was leased or captured for the free files.
    assert_eq!(l.count("extend_lease"), 0);
    assert_eq!(l.count("record_base"), 0);

    // Without the foreign lease the same patch is allowed and every free
    // file joins t1's lease.
    let l =
        FakeLedger::new(&root).with_task(task("t1", Some("w1"), TaskStatus::Running, &["docs/**"]));
    let out = run(
        "codex",
        HookEvent::PreTool,
        &fixture("codex_pre_apply_patch_many.json", &root),
        &ident("w1", &root),
        &l,
        &FakeInbox::default(),
    );
    assert_eq!(out.stdout, "", "{}", out.stdout);
    assert_eq!(l.count("extend_lease"), 4);
}

#[test]
fn codex_secret_read_through_exec_is_denied() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let out = run(
        "codex",
        HookEvent::PreTool,
        &fixture("codex_pre_exec_argv.json", &root),
        &ident("w1", &root),
        &l,
        &FakeInbox::default(),
    );
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny", "{v}");
}

#[test]
fn codex_stop_with_an_unfinished_task_continues() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root).with_task(task(
        "t1",
        Some("w1"),
        TaskStatus::Running,
        &["src/a/**"],
    ));
    let out = run(
        "codex",
        HookEvent::Stop,
        &fixture("codex_stop.json", &root),
        &ident("w1", &root),
        &l,
        &FakeInbox::default(),
    );
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(v["decision"], "block", "{v}");
    assert!(v["reason"].as_str().unwrap().contains("t1"), "{v}");
}

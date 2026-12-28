//! opencode harness: install (plugin, .opencode/opencode.json, package.json),
//! the generated plugin source, normalize (plugin payloads in
//! tests/fakes/opencode_*.json), render round trips, and policies end to end.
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
    normalize("opencode", event, &fixture(name, cwd)).unwrap()
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn json_file(p: &Path) -> Value {
    serde_json::from_str(&read(p)).unwrap()
}

#[test]
fn opencode_is_an_available_mcp_harness() {
    assert!(harness::KINDS.contains(&"opencode"));
    let s = harness::require("opencode").unwrap();
    assert_eq!(s.tools.prefix(), "jonggrang_");
    assert!(s.tools.via_mcp());
    assert!(s.skill_note.contains("jonggrang_"));
    // No permission flags exist; the skill arrives through session_start.
    assert!((s.launch_args)(true).is_empty() && (s.launch_args)(false).is_empty());
    assert_eq!(s.skill_prompt_flag, None);
}

// ───────────────────────── install + plugin source ─────────────────────────

#[test]
fn opencode_install_writes_plugin_config_and_package() {
    let (_d, root) = tmp();
    let dir = root.join(".opencode");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("opencode.json"),
        r#"{"model":"anthropic/x","mcp":{"servers":{"other":{"type":"local","command":["o"]}}}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("package.json"),
        r#"{"dependencies":{"left-pad":"1.0.0"}}"#,
    )
    .unwrap();

    let bin = Path::new("/opt/jg bin/jonggrang");
    let files = install("opencode", &root, bin).unwrap();
    assert_eq!(
        files,
        [
            dir.join("plugins").join("jonggrang.ts"),
            dir.join("opencode.json"),
            dir.join("package.json"),
        ]
    );

    let cfg = json_file(&dir.join("opencode.json"));
    assert_eq!(cfg["model"], "anthropic/x");
    assert_eq!(cfg["$schema"], "https://opencode.ai/config.json");
    assert_eq!(cfg["mcp"]["servers"]["other"]["command"], json!(["o"]));
    let ours = &cfg["mcp"]["servers"]["jonggrang"];
    assert_eq!(ours["type"], "local");
    assert_eq!(ours["command"], json!(["/opt/jg bin/jonggrang", "mcp"]));
    assert_eq!(ours["codemode"], false, "direct tool calls reach the hooks");
    for k in ["JG_AGENT", "JG_ROLE", "JG_KIND", "JG_ROOT"] {
        assert_eq!(ours["environment"][k], format!("{{env:{k}}}"), "{k}");
    }

    let pkg = json_file(&dir.join("package.json"));
    assert_eq!(pkg["dependencies"]["left-pad"], "1.0.0");
    assert_eq!(pkg["dependencies"]["@opencode/plugin"], "latest");

    let first: Vec<String> = files.iter().map(|f| read(f)).collect();
    install("opencode", &root, bin).unwrap();
    let again: Vec<String> = files.iter().map(|f| read(f)).collect();
    assert_eq!(first, again, "install is idempotent");

    install("opencode", &root, Path::new("jonggrang")).unwrap();
    let cfg = json_file(&dir.join("opencode.json"));
    assert_eq!(
        cfg["mcp"]["servers"]["jonggrang"]["command"],
        json!(["jonggrang", "mcp"])
    );
    assert!(read(&files[0]).contains("const BIN: string = \"jonggrang\";"));
}

fn plugin(bin: &str) -> String {
    let (_d, root) = tmp();
    install("opencode", &root, Path::new(bin)).unwrap();
    read(&root.join(".opencode/plugins/jonggrang.ts"))
}

#[test]
fn opencode_plugin_source_wires_every_hook() {
    let src = plugin("/opt/jg \"q\"/jonggrang");
    // The binary is a valid string literal (quotes escaped), placeholder gone.
    assert!(
        src.contains(r#"const BIN: string = "/opt/jg \"q\"/jonggrang";"#),
        "{src}"
    );
    assert!(!src.contains("__JONGGRANG_BIN__"));
    for needle in [
        "import { Plugin } from \"@opencode/plugin\";",
        "export default Plugin.define({",
        "id: \"jonggrang\"",
        "[\"hook\", event, \"--agent\", \"opencode\"]",
        // pre_tool blocks by throwing the reason.
        "ctx.tool.hook(\"execute.before\"",
        "hook(\"pre_tool\"",
        "if (d.decision === \"block\") throw new Error(d.reason);",
        // post_tool context lands in the result.
        "ctx.tool.hook(\"execute.after\"",
        "hook(\"post_tool\"",
        // prompt_submit + session_start context as system text.
        "ctx.session.hook(\"prompt\"",
        "hook(\"prompt_submit\"",
        "ctx.session.hook(\"context\"",
        "hook(\"session_start\"",
        "event.system.push(",
        // stop: session.idle → continue with the reason.
        "\"session.idle\"",
        "hook(\"stop\"",
        "stop_hook_active: active",
        "ctx.session.prompt({ sessionID: sid, text: d.reason })",
    ] {
        assert!(src.contains(needle), "plugin lacks {needle:?}");
    }
    // Our own continuation prompt must not reset the stop loop guard.
    assert!(src.contains("injected.get(sid) === text"), "{src}");
}

// ───────────────────────── normalize ─────────────────────────

#[test]
fn opencode_normalize_tools() {
    let (_d, root) = tmp();
    let i = norm(HookEvent::PreTool, "opencode_pre_shell.json", &root);
    assert_eq!(i.kind, "opencode");
    assert_eq!(
        (i.tool.clone(), i.command.as_deref()),
        (Some(Tool::Bash), Some("cargo test -p jg-hook"))
    );
    assert_eq!(i.session_id.as_deref(), Some("ses_01"));
    assert_eq!(i.cwd.as_deref(), Some(root.to_str().unwrap()));
    assert_eq!(i.raw["call_id"], "call_1");

    let i = norm(HookEvent::PreTool, "opencode_pre_edit.json", &root);
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Edit), Some("src/b/x.rs"))
    );

    let i = norm(HookEvent::PreTool, "opencode_pre_write_v1.json", &root);
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Write), Some("src/a/new.rs"))
    );

    // A multi-file patch is an Edit carrying every path (checked before it runs).
    let i = norm(HookEvent::PreTool, "opencode_pre_patch_many.json", &root);
    assert_eq!(i.tool, Some(Tool::Edit));
    assert_eq!(i.file_paths, ["src/a/lib.rs", "src/a/it's new.rs"]);
    assert_eq!(i.file_path.as_deref(), Some("src/a/lib.rs"));
    assert_eq!(i.command, None);

    let i = norm(HookEvent::PreTool, "opencode_pre_grep.json", &root);
    assert_eq!(
        (i.tool, i.pattern.as_deref(), i.file_path.as_deref()),
        (Some(Tool::Grep), Some("*.key"), Some("src"))
    );

    for (tool, want) in [
        ("read", Tool::Read),
        ("glob", Tool::Glob),
        ("bash", Tool::Bash),
        ("subagent", Tool::Spawn),
        ("task", Tool::Spawn),
        (
            "jonggrang_task_next",
            Tool::Other("jonggrang_task_next".into()),
        ),
    ] {
        let raw = json!({"tool": tool, "input": {}}).to_string();
        let i = normalize("opencode", HookEvent::PreTool, &raw).unwrap();
        assert_eq!(i.tool, Some(want), "{tool}");
    }
    // A one-file patch is an edit of that file.
    let raw = json!({"tool": "patch", "input": {"patchText":
        "*** Begin Patch\n*** Update File: src/b/y.rs\n@@\n-a\n+b\n*** End Patch"}});
    let i = normalize("opencode", HookEvent::PreTool, &raw.to_string()).unwrap();
    assert_eq!(
        (i.tool, i.file_path.as_deref()),
        (Some(Tool::Edit), Some("src/b/y.rs"))
    );
}

#[test]
fn opencode_normalize_post_prompt_stop_session() {
    let (_d, root) = tmp();
    let i = norm(HookEvent::PostTool, "opencode_post_shell.json", &root);
    assert_eq!(i.output.as_deref(), Some("Cargo.toml\nsrc\n"));
    let i = norm(HookEvent::PromptSubmit, "opencode_prompt.json", &root);
    assert_eq!(
        i.prompt.as_deref(),
        Some("Call jonggrang_task_next and start working.")
    );
    let i = norm(HookEvent::Stop, "opencode_stop.json", &root);
    assert_eq!(i.raw["stop_hook_active"], false);
    let i = norm(
        HookEvent::SessionStart,
        "opencode_session_start.json",
        &root,
    );
    assert_eq!((i.tool, i.prompt), (None, None));
    assert!(normalize("opencode", HookEvent::Stop, "").is_ok());
}

// ───────────────────────── render ─────────────────────────

#[test]
fn opencode_render_round_trips_the_decision_the_plugin_reads() {
    for ev in [
        HookEvent::PreTool,
        HookEvent::PostTool,
        HookEvent::PromptSubmit,
        HookEvent::Stop,
        HookEvent::SessionStart,
    ] {
        for d in [
            HookDecision::Block {
                reason: "LEASE GUARD: no".into(),
            },
            HookDecision::Allow {
                context: Some("ctx".into()),
            },
            HookDecision::Allow { context: None },
        ] {
            let o = render("opencode", ev, &d);
            assert_eq!((o.exit_code, o.stderr.as_str()), (0, ""));
            let back: HookDecision = serde_json::from_str(&o.stdout).unwrap();
            assert_eq!(back, d, "{ev:?}");
        }
    }
    let o = render(
        "opencode",
        HookEvent::PreTool,
        &HookDecision::Block { reason: "r".into() },
    );
    let v: Value = serde_json::from_str(&o.stdout).unwrap();
    // The fields the plugin's `hook()` reads.
    assert_eq!(
        (v["decision"].as_str(), v["reason"].as_str()),
        (Some("block"), Some("r"))
    );
}

// ───────────────────────── policies on opencode input ─────────────────────────

fn ident(agent: &str, root: &Path) -> Identity {
    Identity {
        agent: Some(agent.into()),
        role: Some(Role::Worker),
        root: root.to_path_buf(),
    }
}

fn run_fixture(event: HookEvent, name: &str, root: &Path, l: &FakeLedger) -> Value {
    let out = run(
        "opencode",
        event,
        &fixture(name, root),
        &ident("w1", root),
        l,
        &FakeInbox::default(),
    );
    serde_json::from_str(&out.stdout).unwrap()
}

#[test]
fn opencode_edit_into_another_tasks_lease_is_blocked() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root)
        .with_task(task("t1", Some("w1"), TaskStatus::Running, &["src/a/**"]))
        .with_task(task("t2", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    let v = run_fixture(HookEvent::PreTool, "opencode_pre_edit.json", &root, &l);
    assert_eq!(v["decision"], "block", "{v}");
    let r = v["reason"].as_str().unwrap();
    assert!(r.contains("src/b/x.rs") && r.contains("t2"), "{r}");
}

#[test]
fn opencode_patch_touching_a_free_and_a_foreign_file_is_denied_before_running() {
    let (_d, root) = tmp();
    // The fixture patches src/a/lib.rs (t2's) and adds src/a/it's new.rs (free).
    let l = FakeLedger::new(&root)
        .with_task(task("t1", Some("w1"), TaskStatus::Running, &["docs/**"]))
        .with_task(task(
            "t2",
            Some("w2"),
            TaskStatus::Running,
            &["src/a/lib.rs"],
        ));
    let v = run_fixture(
        HookEvent::PreTool,
        "opencode_pre_patch_many.json",
        &root,
        &l,
    );
    assert_eq!(v["decision"], "block", "{v}");
    let r = v["reason"].as_str().unwrap();
    assert!(r.contains("src/a/lib.rs") && r.contains("t2"), "{r}");
    // Nothing was leased or captured for the free file.
    assert_eq!(l.count("extend_lease"), 0);
    assert_eq!(l.count("record_base"), 0);

    // Without the foreign lease the patch is allowed and both files join t1.
    let l =
        FakeLedger::new(&root).with_task(task("t1", Some("w1"), TaskStatus::Running, &["docs/**"]));
    let out = run(
        "opencode",
        HookEvent::PreTool,
        &fixture("opencode_pre_patch_many.json", &root),
        &ident("w1", &root),
        &l,
        &FakeInbox::default(),
    );
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(v["decision"], "allow", "{v}");
    assert_eq!(l.count("extend_lease"), 2);
}

#[test]
fn opencode_grep_over_key_files_is_blocked() {
    let (_d, root) = tmp();
    let v = run_fixture(
        HookEvent::PreTool,
        "opencode_pre_grep.json",
        &root,
        &FakeLedger::new(&root),
    );
    assert_eq!(v["decision"], "block", "{v}");
}

#[test]
fn opencode_stop_with_an_unfinished_task_continues() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root).with_task(task(
        "t1",
        Some("w1"),
        TaskStatus::Running,
        &["src/a/**"],
    ));
    let v = run_fixture(HookEvent::Stop, "opencode_stop.json", &root, &l);
    assert_eq!(v["decision"], "block", "{v}");
    assert!(v["reason"].as_str().unwrap().contains("t1"), "{v}");
}

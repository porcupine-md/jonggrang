//! Hooks and tools handed to each harness at launch (`harness::launch`):
//! per-harness args and env; shared files only in jonggrang's config dir
//! (`<home>/harness/<kind>/<bin-hash>/`), project ones only under
//! `.jonggrang/launch/<kind>/`; never in the project tree or a harness's
//! own home config. `harness::migrate` removes what older inits wrote.
use jg_hook::harness::{self, Launch, Strategy};
use serde_json::Value;
use std::path::{Path, PathBuf};

const BIN: &str = "/opt/jg/jonggrang";

/// Every file under `dir`, relative, sorted.
fn files(dir: &Path) -> Vec<PathBuf> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.push(p.strip_prefix(base).unwrap().to_path_buf());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// A launch with jonggrang's config dir at `<root>/../home` (a temp dir).
fn launch(kind: &str, root: &Path) -> Launch {
    harness::launch_in(kind, root, Path::new(BIN), &home(root)).unwrap()
}

fn home(root: &Path) -> PathBuf {
    root.parent().unwrap().join("home")
}

/// A temp dir holding a project `root` (`<tmp>/p`) and a config home.
fn project() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("p");
    std::fs::create_dir_all(&root).unwrap();
    (d, root)
}

fn shared(root: &Path, kind: &str) -> PathBuf {
    harness::global_dir(&home(root), kind, Path::new(BIN))
}

fn json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn every_available_harness_takes_hooks_at_launch() {
    for k in harness::KINDS {
        assert!(!harness::needs_project_files(k), "{k}");
        let s = harness::get(k).unwrap();
        assert!(
            matches!(
                s.strategies.first(),
                Some(Strategy::Flags(_) | Strategy::Env(_) | Strategy::ProjectLaunch(_))
            ),
            "{k}: launch flags, env or launch-time project files come first"
        );
    }
}

/// A harness whose launch writes project files ([`Strategy::ProjectLaunch`]).
fn writes_project(k: &str) -> bool {
    harness::get(k).is_some_and(|s| {
        s.strategies
            .iter()
            .any(|x| matches!(x, Strategy::ProjectLaunch(_)))
    })
}

#[test]
fn launch_writes_only_to_the_config_dir_and_dot_jonggrang() {
    let (_d, root) = project();
    let root = root.as_path();
    // antigravity loads hooks and MCP only from `.agents/` (tested in
    // adapters_b.rs).
    for k in harness::KINDS.iter().filter(|k| !writes_project(k)) {
        let l = launch(k, root);
        for f in &l.files {
            assert!(
                f.starts_with(shared(root, k)) || f.starts_with(harness::launch_dir(root, k)),
                "{k}: {}",
                f.display()
            );
        }
        // With a model and effort too (opencode writes a project file).
        harness::model_launch(k, root, Some("p/m"), Some(harness::Effort::High)).ok();
    }
    for f in files(root) {
        assert!(f.starts_with(".jonggrang/launch"), "{}", f.display());
    }
    for f in files(&home(root)) {
        assert!(f.starts_with("harness"), "{}", f.display());
    }
}

/// Shared files are keyed by binary and rewritten only when they change.
#[test]
fn shared_files_are_per_binary_and_stable() {
    let (_d, root) = project();
    let a = harness::global_dir(&home(&root), "pi", Path::new("/a/jonggrang"));
    let b = harness::global_dir(&home(&root), "pi", Path::new("/b/jonggrang"));
    assert_ne!(a, b);
    assert_eq!(
        a,
        harness::global_dir(&home(&root), "pi", Path::new("/a/jonggrang"))
    );
    let ext = launch("pi", &root).files[0].clone();
    let t0 = std::fs::metadata(&ext).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    launch("pi", &root);
    assert_eq!(
        std::fs::metadata(&ext).unwrap().modified().unwrap(),
        t0,
        "unchanged: not rewritten"
    );
    // No temp files left behind.
    assert_eq!(
        files(ext.parent().unwrap()),
        [PathBuf::from("jonggrang.ts")]
    );
}

#[test]
fn claude_gets_settings_and_mcp_config_flags() {
    let (_d, root) = project();
    let root = root.as_path();
    let l = launch("claude", root);
    let dir = shared(root, "claude");
    let settings = dir.join("settings.json");
    let mcp = dir.join("mcp.json");
    assert_eq!(
        l.args,
        [
            "--settings".to_string(),
            settings.display().to_string(),
            "--mcp-config".to_string(),
            mcp.display().to_string(),
        ]
    );
    assert!(l.env.is_empty());
    let s = json(&settings);
    assert_eq!(
        s["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        format!("\"{BIN}\" hook pre_tool --agent claude")
    );
    for ev in [
        "PostToolUse",
        "PostToolUseFailure",
        "UserPromptSubmit",
        "Stop",
        "SessionStart",
    ] {
        assert!(s["hooks"][ev].is_array(), "{ev}");
    }
    assert_eq!(s["permissions"]["allow"][0], format!("Bash({BIN} skill:*)"));
    let m = json(&mcp);
    assert_eq!(m["mcpServers"]["jonggrang"]["command"], BIN);
    assert_eq!(m["mcpServers"]["jonggrang"]["args"][0], "mcp");
    // A second launch rewrites the same files: no duplicated hooks.
    launch("claude", root);
    assert_eq!(
        json(&settings)["hooks"]["Stop"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn pi_gets_an_extension_flag() {
    let (_d, root) = project();
    let root = root.as_path();
    let l = launch("pi", root);
    let ext = shared(root, "pi").join("jonggrang.ts");
    assert_eq!(
        l.args,
        ["--extension".to_string(), ext.display().to_string()]
    );
    assert!(l.env.is_empty());
    let src = std::fs::read_to_string(&ext).unwrap();
    assert!(
        src.contains(&format!("const BIN: string = \"{BIN}\";")),
        "bin filled in"
    );
}

#[test]
fn codex_gets_inline_config_overrides() {
    let (_d, root) = project();
    let root = root.as_path();
    let l = launch("codex", root);
    assert!(l.env.is_empty() && l.files.is_empty(), "{l:?}");
    assert_eq!(l.args.len(), 4, "{:?}", l.args);
    assert_eq!(l.args[0], "-c");
    assert_eq!(l.args[2], "-c");
    let mcp = &l.args[1];
    assert!(mcp.starts_with("mcp_servers.jonggrang={"), "{mcp}");
    assert!(mcp.contains(&format!("command=\"{BIN}\"")), "{mcp}");
    assert!(mcp.contains("args=[\"mcp\"]"), "{mcp}");
    for k in ["JG_AGENT", "JG_ROLE", "JG_KIND", "JG_ROOT"] {
        assert!(mcp.contains(&format!("\"{k}\"")), "{mcp}");
    }
    let hooks = &l.args[3];
    assert!(
        hooks.starts_with("hooks={") && hooks.ends_with('}'),
        "{hooks}"
    );
    assert!(
        hooks.contains(&format!(
            r#"PreToolUse=[{{matcher="*",hooks=[{{type="command",command="\"{BIN}\" hook pre_tool --agent codex",timeout=90}}]}}]"#
        )),
        "{hooks}"
    );
    assert!(hooks.contains("Stop=[{hooks=[{"), "{hooks}");
    // Nothing written at all.
    assert!(!root.join(".jonggrang").exists());
    assert!(!home(root).exists());
}

/// TOML basic strings: a quote in the path is escaped once in the MCP
/// command, and the hook command's shell quotes are escaped too.
#[test]
fn codex_overrides_escape_the_binary_path() {
    let (_d, root) = project();
    let o = harness::launch_in(
        "codex",
        &root,
        Path::new("/a \"b\"/jonggrang"),
        &home(&root),
    )
    .unwrap();
    assert!(
        o.args[1].contains(r#"command="/a \"b\"/jonggrang""#),
        "{}",
        o.args[1]
    );
    assert!(
        o.args[3].contains(r#"command="\"/a \"b\"/jonggrang\" hook stop --agent codex""#),
        "{}",
        o.args[3]
    );
}

#[test]
fn opencode_gets_a_config_dir_env() {
    let (_d, root) = project();
    let root = root.as_path();
    let l = launch("opencode", root);
    let dir = shared(root, "opencode");
    assert!(l.args.is_empty());
    assert_eq!(
        l.env,
        [("OPENCODE_CONFIG_DIR".to_string(), dir.display().to_string())]
    );
    assert!(dir.join("plugins/jonggrang.ts").is_file());
    let cfg = json(&dir.join("opencode.json"));
    assert_eq!(cfg["mcp"]["servers"]["jonggrang"]["command"][0], BIN);
    assert!(json(&dir.join("package.json"))["dependencies"].is_object());
}

/// The harnesses an older `jonggrang init` wrote project files for; newer
/// adapters take everything at launch and have nothing to install.
const LEGACY: [&str; 4] = ["claude", "pi", "codex", "opencode"];

/// Project files an older init left (not migrated yet): the launch adds
/// nothing, or every hook would run twice.
#[test]
fn leftover_project_files_still_win_until_migrated() {
    let (_d, root) = project();
    let root = root.as_path();
    for k in LEGACY {
        harness::install(k, root, Path::new(BIN)).unwrap();
        assert_eq!(launch(k, root), Launch::default(), "{k}");
    }
    assert!(!root.join(".jonggrang").exists());
}

/// `migrate` removes exactly what `install` wrote: a project that had only
/// our files is empty again; the user's own settings, servers, hooks and
/// files stay, byte for byte where we never touched them.
#[test]
fn migrate_removes_only_our_files_and_entries() {
    let (_d, root) = project();
    let root = root.as_path();
    for k in LEGACY {
        harness::install(k, root, Path::new(BIN)).unwrap();
    }
    let removed = harness::migrate(root).unwrap();
    assert!(!removed.is_empty());
    assert_eq!(files(root), Vec::<PathBuf>::new(), "only ours was there");
    assert!(
        std::fs::read_dir(root).unwrap().next().is_none(),
        "empty dirs gone too"
    );
    assert!(harness::migrate(root).unwrap().is_empty(), "idempotent");

    // Mixed with user content.
    let w = |p: &str, s: &str| {
        let p = root.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    };
    w(
        ".claude/settings.json",
        r#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]},"permissions":{"allow":["Bash(ls:*)"]}}"#,
    );
    w(".mcp.json", r#"{"mcpServers":{"db":{"command":"pg-mcp"}}}"#);
    w(".codex/config.toml", "model = \"o3\"\n");
    w(".opencode/opencode.json", r#"{"theme":"dark"}"#);
    w(".pi/extensions/mine.ts", "// my extension\n");
    for k in LEGACY {
        harness::install(k, root, Path::new(BIN)).unwrap();
    }
    // A user file at our path without our header is not ours.
    w(".opencode/plugins/jonggrang.ts", "// hand-written\n");
    harness::migrate(root).unwrap();
    let s = json(&root.join(".claude/settings.json"));
    assert_eq!(s["model"], "opus");
    assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 1);
    assert_eq!(s["hooks"]["Stop"][0]["hooks"][0]["command"], "say done");
    assert!(s["hooks"].get("PreToolUse").is_none(), "{s}");
    assert_eq!(s["permissions"]["allow"], serde_json::json!(["Bash(ls:*)"]));
    assert!(s.get("enabledMcpjsonServers").is_none(), "{s}");
    let m = json(&root.join(".mcp.json"));
    assert!(m["mcpServers"]["db"].is_object() && m["mcpServers"].get("jonggrang").is_none());
    assert_eq!(
        std::fs::read_to_string(root.join(".codex/config.toml")).unwrap(),
        "model = \"o3\"\n"
    );
    assert!(!root.join(".codex/hooks.json").exists());
    assert_eq!(json(&root.join(".opencode/opencode.json"))["theme"], "dark");
    assert!(json(&root.join(".opencode/opencode.json"))
        .get("mcp")
        .is_none());
    assert_eq!(
        std::fs::read_to_string(root.join(".opencode/plugins/jonggrang.ts")).unwrap(),
        "// hand-written\n"
    );
    assert!(!root.join(".pi/extensions/jonggrang.ts").exists());
    assert!(root.join(".pi/extensions/mine.ts").is_file());
}

#[test]
fn unknown_kind_is_refused() {
    let err = harness::launch_in(
        "nosuch",
        Path::new("/tmp"),
        Path::new(BIN),
        Path::new("/nonexistent"),
    )
    .unwrap_err();
    assert!(err.to_string().contains("unknown agent kind"), "{err}");
}

/// Files with nothing of jonggrang's in them, empty `{}` and `[]` values
/// included, are not touched by migration: byte for byte, not reformatted.
#[test]
fn migrate_leaves_user_only_files_byte_identical() {
    let (_d, root) = project();
    let root = root.as_path();
    let files: &[(&str, &str)] = &[
        (".claude/settings.json", "{\"env\": {}, \"permissions\": {\"deny\": [], \"allow\": []},\n  \"model\": \"opus\", \"enabledMcpjsonServers\": []}"),
        (".claude/settings.local.json", "{}"),
        (".mcp.json", "{\"mcpServers\": {}}"),
        (".codex/hooks.json", "{\"hooks\": {\"Stop\": [], \"PreToolUse\": [{\"hooks\": []}]}}"),
        (".codex/config.toml", "[mcp_servers]\n"),
        (".opencode/opencode.json", "{\"mcp\": {\"servers\": {}}}"),
        (".opencode/package.json", "{\"dependencies\": {}}"),
    ];
    for (p, body) in files {
        let p = root.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }
    // `{"hooks": {}}` alone must not be deleted either.
    let lone = root.join(".claude/settings.json");
    assert!(harness::migrate(root).unwrap().is_empty());
    for (p, body) in files {
        assert_eq!(&std::fs::read_to_string(root.join(p)).unwrap(), body, "{p}");
    }
    std::fs::write(&lone, "{\"hooks\": {}}").unwrap();
    assert!(harness::migrate(root).unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(&lone).unwrap(), "{\"hooks\": {}}");
}

/// A file holding our entries and the user's empty values: ours go, the
/// user's empties stay (only containers our removal emptied are dropped).
#[test]
fn migrate_keeps_user_empties_beside_our_entries() {
    let (_d, root) = project();
    let root = root.as_path();
    let w = |p: &str, s: &str| {
        let p = root.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    };
    for k in ["claude", "codex"] {
        harness::install(k, root, Path::new(BIN)).unwrap();
    }
    // The user's empty values, next to our entries (the old install merge
    // would have dropped empty event arrays, so add them afterwards).
    let add = |p: &str, f: &dyn Fn(&mut serde_json::Value)| {
        let mut v = json(&root.join(p));
        f(&mut v);
        w(p, &v.to_string());
    };
    add(".claude/settings.json", &|v| {
        v["env"] = serde_json::json!({});
        v["permissions"]["deny"] = serde_json::json!([]);
        v["hooks"]["Notification"] = serde_json::json!([]);
    });
    add(".codex/hooks.json", &|v| {
        v["hooks"]["Stop"] = serde_json::json!([]);
        v["extra"] = serde_json::json!({});
    });
    let changed = harness::migrate(root).unwrap();
    assert!(
        changed.contains(&root.join(".claude/settings.json")),
        "{changed:?}"
    );
    assert_eq!(
        json(&root.join(".claude/settings.json")),
        serde_json::json!({"env": {}, "permissions": {"deny": []}, "hooks": {"Notification": []}})
    );
    assert_eq!(
        json(&root.join(".codex/hooks.json")),
        serde_json::json!({"hooks": {"Stop": []}, "extra": {}})
    );
    assert!(!root.join(".mcp.json").exists());
}

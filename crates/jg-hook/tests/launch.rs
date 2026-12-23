//! Hooks and tools handed to each harness at launch (`harness::launch`):
//! per-harness args and env, generated files only under
//! `.jonggrang/launch/<kind>/`, never in the project or the home dir.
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

fn launch(kind: &str, root: &Path) -> Launch {
    harness::launch(kind, root, Path::new(BIN)).unwrap()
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
            matches!(s.strategies.first(), Some(Strategy::Flags(_) | Strategy::Env(_))),
            "{k}: launch flags or env come first"
        );
    }
}

#[test]
fn launch_writes_only_under_the_launch_dir() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    for k in harness::KINDS {
        let l = launch(k, root);
        let dir = harness::launch_dir(root, k);
        for f in &l.files {
            assert!(f.starts_with(&dir), "{k}: {}", f.display());
        }
    }
    for f in files(root) {
        assert!(f.starts_with(".jonggrang/launch"), "{}", f.display());
    }
}

#[test]
fn claude_gets_settings_and_mcp_config_flags() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let l = launch("claude", root);
    let dir = harness::launch_dir(root, "claude");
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
    assert_eq!(json(&settings)["hooks"]["Stop"].as_array().unwrap().len(), 1);
}

#[test]
fn pi_gets_an_extension_flag() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let l = launch("pi", root);
    let ext = harness::launch_dir(root, "pi").join("jonggrang.ts");
    assert_eq!(l.args, ["--extension".to_string(), ext.display().to_string()]);
    assert!(l.env.is_empty());
    let src = std::fs::read_to_string(&ext).unwrap();
    assert!(src.contains(&format!("const BIN: string = \"{BIN}\";")), "bin filled in");
}

#[test]
fn codex_gets_inline_config_overrides() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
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
    assert!(hooks.starts_with("hooks={") && hooks.ends_with('}'), "{hooks}");
    assert!(
        hooks.contains(&format!(
            r#"PreToolUse=[{{matcher="*",hooks=[{{type="command",command="\"{BIN}\" hook pre_tool --agent codex",timeout=60}}]}}]"#
        )),
        "{hooks}"
    );
    assert!(hooks.contains("Stop=[{hooks=[{"), "{hooks}");
    // Nothing written at all.
    assert!(!root.join(".jonggrang").exists());
}

/// TOML basic strings: a quote in the path is escaped once in the MCP
/// command, and the hook command's shell quotes are escaped too.
#[test]
fn codex_overrides_escape_the_binary_path() {
    let o = harness::launch("codex", Path::new("/tmp"), Path::new("/a \"b\"/jonggrang")).unwrap();
    assert!(o.args[1].contains(r#"command="/a \"b\"/jonggrang""#), "{}", o.args[1]);
    assert!(
        o.args[3].contains(r#"command="\"/a \"b\"/jonggrang\" hook stop --agent codex""#),
        "{}",
        o.args[3]
    );
}

#[test]
fn opencode_gets_a_config_dir_env() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let l = launch("opencode", root);
    let dir = harness::launch_dir(root, "opencode");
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

/// A project that committed `jonggrang init`'s files keeps them; the launch
/// adds nothing, or every hook would run twice.
#[test]
fn project_files_from_init_win() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    for k in harness::KINDS {
        harness::install(k, root, Path::new(BIN)).unwrap();
        assert_eq!(launch(k, root), Launch::default(), "{k}");
    }
    assert!(!root.join(".jonggrang").exists());
}

#[test]
fn unknown_kind_is_refused() {
    let err = harness::launch("nosuch", Path::new("/tmp"), Path::new(BIN)).unwrap_err();
    assert!(err.to_string().contains("unknown agent kind"), "{err}");
}

//! `jonggrang ci watch|status` with a fake gh on PATH, in a temp git repo.
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");
const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/ci/fixtures");

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    /// Holds `gh` and its answer files.
    fake: PathBuf,
}

fn sh(root: &Path, cmd: &str) -> String {
    let o = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{cmd}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

fn world(yaml: &str) -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/store.rs"), "x\n").unwrap();
    std::fs::write(root.join("jonggrang.yaml"), yaml).unwrap();
    sh(
        &root,
        "git init -q && git -c user.email=t@t -c user.name=t add -A && git -c user.email=t@t -c user.name=t commit -qm init",
    );
    let fake = dir.path().join("fake");
    std::fs::create_dir_all(&fake).unwrap();
    std::fs::copy(format!("{FIX}/gh.sh"), fake.join("gh")).unwrap();
    std::fs::set_permissions(fake.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    for f in ["jobs-101.json", "log-101.txt"] {
        std::fs::copy(format!("{FIX}/{f}"), fake.join(f)).unwrap();
    }
    World {
        _dir: dir,
        root,
        fake,
    }
}

impl World {
    fn run(&self, args: &[&str]) -> Output {
        let path = format!(
            "{}:{}",
            self.fake.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        Command::new(BIN)
            .args(args)
            .current_dir(&self.root)
            .env("PATH", path)
            .env("JG_ROOT", &self.root)
            .env("NO_COLOR", "1")
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join(".config"))
            .env_remove("JG_AGENT")
            .env_remove("CANDI_SESSION")
            .env_remove("CANDI_SOCKET_PATH")
            .env_remove("HERDR_SOCKET_PATH")
            .output()
            .expect("spawn jonggrang")
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(
            o.status.success(),
            "jonggrang {args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }

    fn failed_run(&self, sha: &str) {
        std::fs::write(
            self.fake.join(format!("runs-{sha}.json")),
            r#"[{"databaseId":101,"name":"CI","workflowName":"CI","status":"completed","conclusion":"failure","headBranch":"main","url":"https://example.invalid/101"}]"#,
        )
        .unwrap();
    }
}

#[test]
fn ci_help_lists_both_commands() {
    let w = world("");
    let out = w.ok(&["ci", "--help"]);
    assert!(out.contains("status") && out.contains("watch"), "{out}");
    let out = w.ok(&["ci", "watch", "--help"]);
    assert!(out.contains("--sha"), "{out}");
}

#[test]
fn watch_adds_a_fix_task_and_status_shows_it() {
    let w = world("ci:\n  react: true\n");
    let sha = sh(&w.root, "git rev-parse HEAD");
    w.failed_run(&sha);
    let out = w.ok(&["ci", "watch", "--sha", "HEAD"]);
    let id = format!("ci-fix-{}-test", &sha[..7]);
    assert!(out.contains(&format!("added {id}")), "{out}");
    let t: Value = serde_json::from_str(&w.ok(&["--json", "task", "get", &id])).unwrap();
    let goal = t["goal"].as_str().unwrap_or_default();
    assert!(goal.contains("assertion failed"), "{t}");
    assert_eq!(t["paths"], serde_json::json!(["src/store.rs"]));
    // No workflow file and no Cargo.toml here: no gate can be derived.
    assert!(t["accept"].is_null(), "{t}");
    // Watching again adds nothing.
    let out = w.ok(&["ci", "watch", "--sha", &sha]);
    assert!(!out.contains("added"), "{out}");
    let st: Value = serde_json::from_str(&w.ok(&["--json", "ci", "status"])).unwrap();
    assert_eq!(st["react"], true);
    assert_eq!(st["gh"], "ok");
    assert_eq!(st["commits"][0]["sha"], sha);
    assert_eq!(st["commits"][0]["tasks"], serde_json::json!([id]));
    let text = w.ok(&["ci", "status"]);
    assert!(text.contains("✗ CI (failure)"), "{text}");
}

#[test]
fn gh_missing_means_off() {
    let w = world("ci:\n  react: true\n");
    std::fs::remove_file(w.fake.join("gh")).unwrap();
    let o = Command::new(BIN)
        .args(["ci", "watch"])
        .current_dir(&w.root)
        .env("PATH", "/usr/bin:/bin")
        .env("JG_ROOT", &w.root)
        .env("HOME", &w.root)
        .env("XDG_CONFIG_HOME", w.root.join(".config"))
        .env_remove("JG_AGENT")
        .output()
        .unwrap();
    // A real gh in /usr/bin would be logged out here (HOME is empty).
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("not installed") || err.contains("not logged in"),
        "{err}"
    );
}

#[test]
fn react_off_adds_no_task() {
    let w = world("ci:\n  react: false\n");
    let sha = sh(&w.root, "git rev-parse HEAD");
    w.failed_run(&sha);
    let out = w.ok(&["ci", "watch"]);
    assert!(out.contains("ci.react is off"), "{out}");
    let tasks = w.ok(&["task", "list"]);
    assert!(!tasks.contains("ci-fix"), "{tasks}");
}

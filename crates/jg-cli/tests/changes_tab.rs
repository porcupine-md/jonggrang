//! The `changes` tab: in the default team between `files` and `git`,
//! dropped by `up --no-files`, and `jonggrang files --changes` parses.
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env("XDG_CONFIG_HOME", root.join("xdg"))
        .env("HOME", root)
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("JG_KIND")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_PANE_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn jonggrang")
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let o = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["init", "-q"])
        .output()
        .unwrap();
    assert!(o.status.success());
    dir
}

fn tabs(root: &Path, extra: &[&str]) -> Vec<(String, String)> {
    let mut args = vec!["--json", "up", "--dry-run"];
    args.extend_from_slice(extra);
    let o = run(root, &args);
    assert!(
        o.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let v: Value = serde_json::from_slice(&o.stdout).expect("JSON");
    v["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["name"].as_str().unwrap().to_string(),
                t["kind"].as_str().unwrap_or("agents").to_string(),
            )
        })
        .collect()
}

#[test]
fn the_default_team_has_a_changes_tab_between_files_and_git() {
    let dir = project();
    let t = tabs(dir.path(), &[]);
    let names: Vec<&str> = t.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(names, ["team", "files", "changes", "git", "issues"]);
    assert_eq!(t[2].1, "changes");
    assert_eq!(t[4].1, "issues");
    // --no-files drops the file viewer tabs (files, changes, issues).
    let t = tabs(dir.path(), &["--no-files"]);
    let names: Vec<&str> = t.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(names, ["team", "git"]);
}

#[test]
fn a_project_file_keeps_its_own_tabs() {
    let dir = project();
    std::fs::write(
        dir.path().join("jonggrang.yaml"),
        "tabs:\n  - name: team\n    board: right\n  - name: files\n    kind: files\nagents:\n  - {name: lead, role: lead, harness: claude, tab: team}\n",
    )
    .unwrap();
    let t = tabs(dir.path(), &["--config", "project"]);
    let names: Vec<&str> = t.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(names, ["team", "files"]);
}

#[test]
fn files_changes_needs_a_terminal_and_conflicts_with_diffs() {
    let dir = project();
    let o = run(dir.path(), &["files", "--here", "--changes"]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("needs a terminal"), "{err}");
    let o = run(dir.path(), &["files", "--here", "--changes", "--diffs"]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("cannot be used with"), "{err}");
}

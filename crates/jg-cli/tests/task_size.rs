//! `task add` warns (never refuses) when a task looks too big for one
//! context: a lease over a whole crate, a glob over 40 files, more than 8
//! lease globs, or a long goal listing many parts.
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

/// `jonggrang args` in `root` as a human (no agent).
fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_PANE_ID")
        .output()
        .unwrap()
}

fn git(root: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}");
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    std::fs::create_dir_all(root.join("crates/big/src")).unwrap();
    std::fs::write(root.join("crates/big/Cargo.toml"), "[package]\n").unwrap();
    for i in 0..45 {
        std::fs::write(root.join(format!("crates/big/src/f{i}.rs")), "").unwrap();
    }
    d
}

#[test]
fn whole_crate_lease_warns_but_adds() {
    let d = project();
    let root = d.path();
    let o = run(
        root,
        &[
            "task",
            "add",
            "--id",
            "huge",
            "--title",
            "Huge",
            "--paths",
            "crates/big/**",
        ],
    );
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(err.contains("task huge may be too big"), "{err}");
    assert!(err.contains("whole crate/package `crates/big`"), "{err}");
    assert!(err.contains("task_split"), "{err}");
    // Added all the same.
    let g = run(root, &["task", "get", "huge"]);
    assert!(g.status.success());

    // A broad sub-glob is counted; --json carries the reasons.
    let o = run(
        root,
        &[
            "--json",
            "task",
            "add",
            "--id",
            "src",
            "--title",
            "Src",
            "--paths",
            "crates/big/src/**",
        ],
    );
    assert!(o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let w = v["size_warnings"][0].as_str().unwrap();
    assert!(w.contains("matches 45 files"), "{w}");
}

#[test]
fn small_task_has_no_warning() {
    let d = project();
    let root = d.path();
    let o = run(
        root,
        &[
            "task",
            "add",
            "--id",
            "small",
            "--title",
            "Small",
            "--paths",
            "crates/big/src/f1.rs,crates/big/src/f2.rs",
        ],
    );
    assert!(o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!err.contains("too big"), "{err}");
}

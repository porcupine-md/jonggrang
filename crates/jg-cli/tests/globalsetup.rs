//! `jonggrang setup` writes the global team config under a temp
//! XDG_CONFIG_HOME. Tests have no terminal, so setup never asks here (the
//! questions are unit-tested in globalsetup.rs).
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(cwd)
        .env("JG_ROOT", cwd)
        .env("NO_COLOR", "1")
        .env("XDG_CONFIG_HOME", home.join("xdg"))
        .env("HOME", home)
        .env("CANDI_SOCKET_PATH", home.join("no-candi.sock"))
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .output()
        .expect("spawn jonggrang")
}

fn ok(home: &Path, args: &[&str]) -> String {
    let o = run(home, home, args);
    assert!(
        o.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn global(home: &Path) -> PathBuf {
    home.join("xdg/jonggrang/jonggrang.yaml")
}

fn read(home: &Path) -> String {
    std::fs::read_to_string(global(home)).unwrap()
}

#[test]
fn flags_with_yes_write_the_file_atomically() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let out = ok(
        h,
        &[
            "setup",
            "--lead",
            "pi",
            "--max-agents",
            "4",
            "--layout",
            "grid",
            "--board",
            "bottom",
            "--no-git",
            "--worker",
            "claude",
            "--worker",
            "pi",
            "--yes",
        ],
    );
    assert!(out.contains("wrote"), "{out}");
    let src = read(h);
    assert!(src.starts_with("# jonggrang global team"), "{src}");
    for want in [
        "max_agents: 4",
        "layout: grid",
        "board: bottom",
        "harness: pi",
        "worker-2",
    ] {
        assert!(src.contains(want), "missing {want:?}:\n{src}");
    }
    assert!(
        src.contains("kind: files") && !src.contains("kind: git"),
        "{src}"
    );
    // Only the file itself: no temp file left beside it, nothing else made.
    let dir: Vec<_> = std::fs::read_dir(global(h).parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(dir, ["jonggrang.yaml"]);
    assert!(!h.join("xdg/herdr").exists());
}

#[test]
fn print_and_no_terminal_write_nothing() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    // --print: the YAML, nothing written (even with --yes).
    let out = ok(h, &["setup", "--print", "--yes"]);
    assert!(
        out.contains("max_agents: 6") && out.contains("name: lead"),
        "{out}"
    );
    assert!(!global(h).exists());
    // No terminal, no --yes: printed, a note on stderr, nothing written.
    let o = run(h, h, &["setup", "--lead", "pi"]);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("harness: pi"));
    assert!(String::from_utf8_lossy(&o.stderr).contains("pass --yes"));
    assert!(!global(h).exists());
    // --json reports it.
    let v: Value = serde_json::from_str(&ok(h, &["--json", "setup", "--max-agents", "3"])).unwrap();
    assert_eq!(
        (v["written"].as_bool(), v["team"]["max_agents"].as_u64()),
        (Some(false), Some(3))
    );
}

#[test]
fn existing_file_is_kept_or_updated_by_flags() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    ok(h, &["setup", "--lead", "pi", "--worker", "claude", "--yes"]);
    let first = read(h);
    // Without --yes it stays as it is.
    ok(h, &["setup", "--max-agents", "9"]);
    assert_eq!(read(h), first);
    // --yes: flags change only what they name; the rest comes from the file.
    ok(h, &["setup", "--max-agents", "9", "--yes"]);
    let src = read(h);
    assert!(src.contains("max_agents: 9"), "{src}");
    assert!(
        src.contains("harness: pi") && src.contains("worker-1"),
        "{src}"
    );
    // Bad values are refused and the file is untouched.
    for bad in [
        &["setup", "--lead", "nosuch", "--yes"][..],
        &["setup", "--layout", "spiral", "--yes"],
        &["setup", "--max-agents", "1", "--yes"],
    ] {
        let o = run(h, h, bad);
        assert!(!o.status.success(), "{bad:?} accepted");
    }
    assert_eq!(read(h), src);
    let o = run(h, h, &["setup", "--max-agents", "1", "--yes"]);
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("max_agents"),
        "{o:?}"
    );
}

#[test]
fn up_uses_the_written_global_config() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    ok(
        h,
        &[
            "setup",
            "--lead",
            "pi",
            "--worker",
            "claude",
            "--no-files",
            "--yes",
        ],
    );
    // A project without its own team file.
    let proj = h.join("proj");
    std::fs::create_dir(&proj).unwrap();
    assert!(Command::new("git")
        .arg("-C")
        .arg(&proj)
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success());
    let o = run(h, &proj, &["init"]);
    assert!(o.status.success());
    std::fs::remove_file(proj.join("jonggrang.yaml")).unwrap();
    let o = run(h, &proj, &["--json", "up", "--dry-run"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["agents"][0]["harness"], "pi");
    assert_eq!(v["agents"][1]["name"], "worker-1");
    assert_eq!(
        v["tabs"].as_array().unwrap().len(),
        2,
        "team + git, no files"
    );
}

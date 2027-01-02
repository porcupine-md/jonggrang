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
    let o = run(h, &proj, &["up", "--no-start"]);
    assert!(o.status.success());
    assert!(!proj.join("jonggrang.yaml").exists());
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

/// Without a terminal a new project uses the global team, and no example
/// `jonggrang.yaml` is left there to win over it.
#[test]
fn up_without_a_terminal_leaves_no_example_over_the_global_team() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    ok(h, &["setup", "--lead", "pi", "--yes"]);
    for (i, args) in [
        &["up", "--default", "--dry-run"][..],
        &["up", "--no-interactive", "--dry-run"],
        &["up", "--config", "global", "--dry-run"],
    ]
    .iter()
    .enumerate()
    {
        let p = h.join(format!("p{i}"));
        std::fs::create_dir(&p).unwrap();
        let out = ok_in(h, &p, args);
        assert!(out.contains("harness: pi"), "{args:?}: {out}");
        assert!(!p.join("jonggrang.yaml").exists(), "{args:?}");
    }
    let p = h.join("setup-only");
    std::fs::create_dir(&p).unwrap();
    ok_in(h, &p, &["up", "--no-interactive", "--no-start"]);
    assert!(!p.join("jonggrang.yaml").exists());
}

/// Without a global team the example is still written, but not by a dry run.
#[test]
fn up_without_a_global_team_writes_the_example() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let p = h.join("p");
    std::fs::create_dir(&p).unwrap();
    ok_in(h, &p, &["up", "--default", "--dry-run"]);
    assert!(!p.join("jonggrang.yaml").exists());
    ok_in(h, &p, &["up", "--no-interactive", "--no-start"]);
    assert!(p.join("jonggrang.yaml").exists());
}

fn git_project(h: &Path) -> PathBuf {
    let proj = h.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    assert!(Command::new("git")
        .arg("-C")
        .arg(&proj)
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success());
    proj
}

fn ok_in(home: &Path, cwd: &Path, args: &[&str]) -> String {
    let o = run(home, cwd, args);
    assert!(
        o.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn up_no_start_flags_edit_the_project_file_in_place() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let proj = git_project(h);
    let file = proj.join("jonggrang.yaml");
    // A fresh set-up writes the commented example; flags edit it.
    ok_in(
        h,
        &proj,
        &[
            "up",
            "--no-start",
            "--lead",
            "claude:opus@high",
            "--workers",
            "2",
        ],
    );
    let src = std::fs::read_to_string(&file).unwrap();
    assert!(
        src.starts_with("# jonggrang team: what `jonggrang up` starts."),
        "{src}"
    );
    assert!(
        src.contains("# autoscale: let the board size the team"),
        "{src}"
    );
    assert!(
        src.contains("model: opus") && src.contains("effort: high"),
        "{src}"
    );
    assert!(src.contains("worker-2"), "{src}");
    assert!(proj.join(".jonggrang/state.db").is_file());
    // A hand-written key and a comment the wizard does not know survive an
    // edit; only max_agents changes.
    let mine = src.replace(
        "max_agents: 6\n",
        "max_agents: 6\n# mine\nenv_passthrough: [DATABASE_URL]\n",
    );
    std::fs::write(&file, &mine).unwrap();
    ok_in(h, &proj, &["up", "--no-start", "--max-agents", "9"]);
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(after, mine.replace("max_agents: 6\n", "max_agents: 9\n"));
    assert!(
        !proj.join("jonggrang.yaml.bak").exists(),
        "nothing was lost"
    );
    // A plain `up --no-start` leaves it alone.
    ok_in(h, &proj, &["up", "--no-start"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after);
    // A bad SPEC names its flag and changes nothing.
    let o = run(h, &proj, &["up", "--no-start", "--workers", "pi@turbo"]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("--worker \"pi@turbo\""), "{err}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after);
}

#[test]
fn team_show_and_set_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let proj = git_project(h);
    // No file: the built-in team.
    let v: Value = serde_json::from_str(&ok_in(h, &proj, &["--json", "team", "show"])).unwrap();
    assert_eq!(v["exists"], false);
    assert_eq!(v["answers"]["lead"], "claude");
    let v: Value = serde_json::from_str(&ok_in(
        h,
        &proj,
        &[
            "--json",
            "team",
            "set",
            "--lead",
            "pi:openai/gpt-5.5@high",
            "--worker",
            "codex@low",
            "--reviewer",
            "claude:opus@max",
            "--profile",
            "deep=pi@high",
            "--board",
            "tab",
        ],
    ))
    .unwrap();
    assert_eq!(v["written"], true, "{v}");
    let v: Value = serde_json::from_str(&ok_in(h, &proj, &["--json", "team", "show"])).unwrap();
    let a = &v["answers"];
    assert_eq!(a["lead"], "pi:openai/gpt-5.5@high");
    assert_eq!(a["workers"], serde_json::json!(["codex@low"]));
    assert_eq!(a["reviewer"], "claude:opus@max");
    assert_eq!(a["profiles"]["deep"], "pi@high");
    assert_eq!(a["board"], "tab");
    // The same values again: unchanged, not rewritten.
    let v: Value = serde_json::from_str(&ok_in(
        h,
        &proj,
        &["--json", "team", "set", "--reviewer", "claude:opus@max"],
    ))
    .unwrap();
    assert_eq!(
        (v["changed"].as_bool(), v["written"].as_bool()),
        (Some(false), Some(false))
    );
    // Removing the reviewer and the profile.
    ok_in(
        h,
        &proj,
        &[
            "team",
            "set",
            "--reviewer",
            "none",
            "--profile",
            "deep=none",
        ],
    );
    let v: Value = serde_json::from_str(&ok_in(h, &proj, &["--json", "team", "show"])).unwrap();
    assert_eq!(v["answers"]["reviewer"], Value::Null);
    assert_eq!(v["answers"]["profiles"], serde_json::json!({}));
    // --global goes to the global file.
    ok_in(h, &proj, &["team", "set", "--global", "--max-agents", "4"]);
    assert!(read(h).contains("max_agents: 4"));
    let v: Value =
        serde_json::from_str(&ok_in(h, &proj, &["--json", "team", "show", "--global"])).unwrap();
    assert_eq!(
        (v["scope"].as_str(), v["answers"]["max_agents"].as_u64()),
        (Some("global"), Some(4))
    );
    // up --lead/--workers take SPECs too.
    let o = run(
        h,
        &proj,
        &[
            "--json",
            "up",
            "--dry-run",
            "--lead",
            "claude:opus@max",
            "--workers",
            "pi@high",
        ],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(
        (
            v["agents"][0]["model"].as_str(),
            v["agents"][1]["effort"].as_str()
        ),
        (Some("opus"), Some("high"))
    );
}

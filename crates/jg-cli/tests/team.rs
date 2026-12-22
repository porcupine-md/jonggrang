//! The team file `jonggrang.yaml`: parse, validate, defaults and flag
//! overrides, seen through `jonggrang up --dry-run` (no candi involved).
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .output()
        .expect("spawn jonggrang")
}

/// An initialised project (git repo, `jonggrang init`).
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let ok = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(d.path())
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}");
    };
    ok(&["init", "-q"]);
    ok(&["config", "user.email", "t@example.com"]);
    ok(&["config", "user.name", "T"]);
    let o = run(d.path(), &["init"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    d
}

/// The team `up` would start, as JSON.
fn dry(root: &Path, extra: &[&str]) -> Value {
    let mut args = vec!["--json", "up", "--dry-run"];
    args.extend(extra);
    let o = run(root, &args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}

/// `up --dry-run` refuses the file: stderr.
fn refused(root: &Path, yaml: &str) -> String {
    std::fs::write(root.join("jonggrang.yaml"), yaml).unwrap();
    let o = run(root, &["up", "--dry-run"]);
    assert!(!o.status.success(), "accepted:\n{yaml}");
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn names(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn init_writes_an_example_that_is_the_default_team() {
    let d = project();
    let src = std::fs::read_to_string(d.path().join("jonggrang.yaml")).unwrap();
    assert!(src.starts_with("# jonggrang team"), "{src}");
    let from_file = dry(d.path(), &[]);
    // Without the file: the same team (today's default).
    std::fs::remove_file(d.path().join("jonggrang.yaml")).unwrap();
    let default = dry(d.path(), &[]);
    assert_eq!(from_file, default);
    assert_eq!(names(&default, "tabs"), ["team", "files", "git"]);
    assert_eq!(names(&default, "agents"), ["lead", "worker-1", "worker-2"]);
    let a = &default["agents"];
    assert_eq!(
        (a[0]["role"].as_str(), a[0]["harness"].as_str()),
        (Some("lead"), Some("claude"))
    );
    assert_eq!(a[2]["harness"], "pi");
    assert_eq!(default["tabs"][0]["layout"], "main-top");
    assert_eq!(default["tabs"][0]["board"], "right");
    assert_eq!(default["tabs"][2]["kind"], "git");
    // init never overwrites an existing team file.
    std::fs::write(d.path().join("jonggrang.yaml"), "tabs: []\n").unwrap();
    assert!(run(d.path(), &["init"]).status.success());
    assert_eq!(
        std::fs::read_to_string(d.path().join("jonggrang.yaml")).unwrap(),
        "tabs: []\n"
    );
}

#[test]
fn a_custom_team_parses_with_defaults() {
    let d = project();
    std::fs::write(
        d.path().join("jonggrang.yaml"),
        "tabs:
  - name: core
    layout: grid
    board: bottom
  - name: review
    layout: columns
agents:
  - name: alice
    harness: claude
    tab: core
  - name: bob
    harness: pi
    tab: core
  - name: checker
    role: reviewer
    harness: claude
    tab: review
",
    )
    .unwrap();
    let v = dry(d.path(), &[]);
    assert_eq!(names(&v, "tabs"), ["core", "review"]);
    assert_eq!(v["tabs"][1]["board"], Value::Null, "board defaults to none");
    assert_eq!(v["agents"][0]["role"], "worker", "role defaults to worker");
    assert_eq!(v["agents"][2]["role"], "reviewer");
    assert_eq!(v["agents"][2]["tab"], "review");
    // --no-files has nothing to drop here; the team is unchanged.
    assert_eq!(dry(d.path(), &["--no-files"]), v);
}

#[test]
fn flags_override_the_agents() {
    let d = project();
    let v = dry(d.path(), &["--lead", "pi", "--workers", "claude"]);
    assert_eq!(names(&v, "agents"), ["lead", "worker-1"]);
    assert_eq!(v["agents"][0]["harness"], "pi");
    assert_eq!(v["agents"][1]["tab"], "team");
    // Tabs stay from the file; --no-files drops the files tab.
    assert_eq!(names(&v, "tabs"), ["team", "files", "git"]);
    let v = dry(
        d.path(),
        &["--lead", "none", "--workers", "pi,pi", "--no-files"],
    );
    assert_eq!(names(&v, "agents"), ["worker-1", "worker-2"]);
    assert_eq!(names(&v, "tabs"), ["team", "git"]);
    // Only --workers: the lead stays claude.
    let v = dry(d.path(), &["--workers", "pi"]);
    assert_eq!(v["agents"][0]["harness"], "claude");
    assert_eq!(names(&v, "agents"), ["lead", "worker-1"]);
}

#[test]
fn validation_errors_name_the_field_and_line() {
    let d = project();
    let tabs = "tabs:\n  - name: team\n    board: right\n  - name: files\n    kind: files\n";
    let cases: &[(&str, &[&str])] = &[
        (
            "agents:\n  - name: a\n    harness: claude\n    tab: team\n  - name: a\n    harness: pi\n    tab: team\n",
            &["line 10", "agents[1].name", "duplicate agent"],
        ),
        (
            "agents:\n  - name: x\n    role: lead\n    harness: claude\n    tab: team\n  - name: y\n    role: lead\n    harness: pi\n    tab: team\n",
            &["line 12", "agents[1].role", "at most one lead"],
        ),
        (
            "agents:\n  - name: x\n    harness: codex\n    tab: team\n",
            &["line 8", "agents[0].harness", "codex"],
        ),
        (
            "agents:\n  - name: x\n    harness: pi\n    tab: nowhere\n",
            &["line 9", "agents[0].tab", "no tab named"],
        ),
        (
            "agents:\n  - name: x\n    harness: pi\n    tab: files\n",
            &["line 9", "agents[0].tab", "not an agents tab"],
        ),
        (
            "agents:\n  - name: Bad_Name\n    harness: pi\n    tab: team\n",
            &["line 7", "agents[0].name", "lowercase"],
        ),
        (
            "agents:\n  - name: x\n    harness: pi\n    tab: team\n    colour: red\n",
            &["line 10", "colour"],
        ),
        (
            "agents:\n  - name: x\n    role: boss\n    harness: pi\n    tab: team\n",
            &["line 8", "agents[0].role", "boss"],
        ),
    ];
    for (agents, want) in cases {
        let e = refused(d.path(), &format!("{tabs}{agents}"));
        for w in *want {
            assert!(e.contains(w), "missing {w:?} in:\n{e}");
        }
    }
    // Board: exactly one, and only on an agents tab.
    let agents = "agents:\n  - name: x\n    harness: pi\n    tab: team\n";
    let e = refused(d.path(), &format!("tabs:\n  - name: team\n{agents}"));
    assert!(e.contains("exactly one tab"), "{e}");
    let e = refused(
        d.path(),
        &format!("tabs:\n  - name: team\n    board: right\n  - name: f\n    kind: files\n    board: bottom\n{agents}"),
    );
    assert!(e.contains("tabs[1].board") && e.contains("line 6"), "{e}");
    let e = refused(
        d.path(),
        &format!("tabs:\n  - name: team\n    board: right\n  - name: team\n{agents}"),
    );
    assert!(e.contains("duplicate tab") && e.contains("line 4"), "{e}");
}

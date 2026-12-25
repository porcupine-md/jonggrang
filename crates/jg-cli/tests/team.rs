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
        // The global team file lives here, never in the real ~/.config.
        .env("XDG_CONFIG_HOME", root.join(".xdg"))
        .env("HOME", root)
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
    let o = run(d.path(), &["up", "--no-start"]);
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

/// The global team file under the test's XDG_CONFIG_HOME.
fn global(root: &Path) -> std::path::PathBuf {
    root.join(".xdg/jonggrang/jonggrang.yaml")
}

fn write_global(root: &Path, yaml: &str) {
    std::fs::create_dir_all(global(root).parent().unwrap()).unwrap();
    std::fs::write(global(root), yaml).unwrap();
}

/// A one-tab team with these agent names (all claude workers but the first).
fn team_of(agents: &[&str]) -> String {
    let mut s = String::from("tabs:\n  - name: team\n    board: right\nagents:\n");
    for (i, a) in agents.iter().enumerate() {
        let role = if i == 0 { "lead" } else { "worker" };
        s += &format!("  - name: {a}\n    role: {role}\n    harness: claude\n    tab: team\n");
    }
    s
}

#[test]
fn init_writes_an_example_that_is_the_default_team() {
    let d = project();
    let src = std::fs::read_to_string(d.path().join("jonggrang.yaml")).unwrap();
    assert!(src.starts_with("# jonggrang team"), "{src}");
    assert!(src.contains("max_agents: 6"), "{src}");
    assert!(src.contains("~/.config/jonggrang/jonggrang.yaml"), "{src}");
    let from_file = dry(d.path(), &[]);
    // Without any config: the same team, the lead alone.
    std::fs::remove_file(d.path().join("jonggrang.yaml")).unwrap();
    let default = dry(d.path(), &[]);
    assert_eq!(from_file, default);
    assert_eq!(
        names(&default, "tabs"),
        ["team", "files", "changes", "git", "issues"]
    );
    assert_eq!(names(&default, "agents"), ["lead"]);
    assert_eq!(default["max_agents"], 6);
    let a = &default["agents"];
    assert_eq!(
        (a[0]["role"].as_str(), a[0]["harness"].as_str()),
        (Some("lead"), Some("claude"))
    );
    assert_eq!(default["tabs"][0]["layout"], "main-top");
    assert_eq!(default["tabs"][0]["board"], "right");
    assert_eq!(default["tabs"][2]["kind"], "changes");
    assert_eq!(default["tabs"][3]["kind"], "git");
    // init never overwrites an existing team file.
    std::fs::write(d.path().join("jonggrang.yaml"), "tabs: []\n").unwrap();
    assert!(run(d.path(), &["up", "--no-start"]).status.success());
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
    // Tabs stay from the file; --no-files drops the file viewer tabs.
    assert_eq!(
        names(&v, "tabs"),
        ["team", "files", "changes", "git", "issues"]
    );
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
            "agents:\n  - name: x\n    harness: nosuch\n    tab: team\n",
            &["line 8", "agents[0].harness", "nosuch"],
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

#[test]
fn config_selection_project_global_none_and_flag() {
    let d = project();
    let root = d.path();
    let agents = |extra: &[&str]| names(&dry(root, extra), "agents");
    std::fs::write(root.join("jonggrang.yaml"), team_of(&["boss", "p1"])).unwrap();
    write_global(root, &team_of(&["chief", "g1", "g2"]));
    // Both, no terminal (tests have none): the project file, no prompt.
    assert_eq!(agents(&[]), ["boss", "p1"]);
    let o = run(root, &["up", "--dry-run"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("team config: project") && !err.contains("Use which"),
        "{err}"
    );
    // --config wins.
    assert_eq!(agents(&["--config", "global"]), ["chief", "g1", "g2"]);
    assert_eq!(agents(&["--config", "project"]), ["boss", "p1"]);
    std::fs::write(root.join("other.yaml"), team_of(&["solo"])).unwrap();
    assert_eq!(agents(&["--config", "other.yaml"]), ["solo"]);
    assert!(!run(root, &["up", "--dry-run", "--config", "nope.yaml"])
        .status
        .success());
    // Only the global file: it, without asking.
    std::fs::remove_file(root.join("jonggrang.yaml")).unwrap();
    assert_eq!(agents(&[]), ["chief", "g1", "g2"]);
    assert!(!run(root, &["up", "--dry-run", "--config", "project"])
        .status
        .success());
    // Neither: the lead alone.
    std::fs::remove_file(global(root)).unwrap();
    assert_eq!(agents(&[]), ["lead"]);
    assert!(!run(root, &["up", "--dry-run", "--config", "global"])
        .status
        .success());
}

#[test]
fn max_agents_defaults_to_6_and_must_fit_the_agents() {
    let d = project();
    let three = team_of(&["l", "w1", "w2"]);
    std::fs::write(d.path().join("jonggrang.yaml"), &three).unwrap();
    assert_eq!(dry(d.path(), &[])["max_agents"], 6);
    let e = refused(d.path(), &format!("max_agents: 2\n{three}"));
    assert!(
        e.contains("max_agents") && e.contains("line 1") && e.contains("3 agent"),
        "{e}"
    );
    std::fs::write(
        d.path().join("jonggrang.yaml"),
        format!("max_agents: 3\n{three}"),
    )
    .unwrap();
    assert_eq!(dry(d.path(), &[])["max_agents"], 3);
    // Flags asking for more agents raise it.
    let v = dry(d.path(), &["--workers", "pi,pi,pi"]);
    assert_eq!(v["max_agents"], 4);
}

// ───────────── autoscale ─────────────

/// A one-tab team, the lead alone (8 lines).
const LEAD_ONLY: &str = "tabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n";

#[test]
fn autoscale_is_off_unless_the_block_says_otherwise() {
    let d = project();
    let file = d.path().join("jonggrang.yaml");
    std::fs::write(&file, LEAD_ONLY).unwrap();
    assert_eq!(
        dry(d.path(), &[])["autoscale"],
        Value::Null,
        "no block, no key"
    );
    // Only `enabled: true`: the rest defaults.
    std::fs::write(&file, format!("{LEAD_ONLY}autoscale:\n  enabled: true\n")).unwrap();
    let a = &dry(d.path(), &[])["autoscale"];
    assert_eq!(a["enabled"], true);
    assert_eq!(a["min_workers"], 1);
    assert_eq!(a["harnesses"], serde_json::json!(["claude", "pi"]));
    assert_eq!(a["idle_secs"], 300);
    // Explicit values round-trip.
    std::fs::write(
        &file,
        format!("{LEAD_ONLY}autoscale:\n  enabled: false\n  min_workers: 3\n  harnesses: [pi]\n  idle_secs: 45\n"),
    )
    .unwrap();
    let a = &dry(d.path(), &[])["autoscale"];
    assert_eq!(a["enabled"], false);
    assert_eq!(a["min_workers"], 3);
    assert_eq!(a["harnesses"], serde_json::json!(["pi"]));
    assert_eq!(a["idle_secs"], 45);
}

#[test]
fn autoscale_errors_name_the_field_and_line() {
    let d = project();
    // `autoscale:` is line 9 of the file.
    let cases: &[(&str, &[&str])] = &[
        (
            "autoscale:\n  harnesses: [nosuch]\n",
            &["line 10", "autoscale.harnesses", "nosuch"],
        ),
        (
            "autoscale:\n  enabled: true\n  harnesses: []\n",
            &["line 11", "autoscale.harnesses", "at least one"],
        ),
        (
            "autoscale:\n  idle_secs: 0\n",
            &["line 10", "autoscale.idle_secs"],
        ),
        (
            "autoscale:\n  min_workers: 6\n",
            &[
                "line 10",
                "autoscale.min_workers",
                "5 worker slot",
                "max_agents 6",
            ],
        ),
        ("autoscale:\n  colour: red\n", &["line 10", "colour"]),
    ];
    for (block, want) in cases {
        let e = refused(d.path(), &format!("{LEAD_ONLY}{block}"));
        for w in *want {
            assert!(e.contains(w), "missing {w:?} in:\n{e}");
        }
    }
    // min_workers fits when max_agents leaves room beside the lead.
    std::fs::write(
        d.path().join("jonggrang.yaml"),
        format!("max_agents: 4\n{LEAD_ONLY}autoscale:\n  enabled: true\n  min_workers: 3\n"),
    )
    .unwrap();
    assert_eq!(dry(d.path(), &[])["autoscale"]["min_workers"], 3);
    // Flags raising max_agents do not change the block.
    assert_eq!(
        dry(d.path(), &["--workers", "pi,pi"])["autoscale"]["min_workers"],
        3
    );
    // A block equal to the default is nothing written: not held against
    // max_agents, and left out of the output.
    std::fs::write(
        d.path().join("jonggrang.yaml"),
        format!("max_agents: 1\n{LEAD_ONLY}autoscale:\n  enabled: false\n"),
    )
    .unwrap();
    assert_eq!(dry(d.path(), &[])["autoscale"], Value::Null);
}

//! CI reactions against a fake gh (fixtures/gh.sh) and a temp ledger.
use super::*;
use jg_proto::AgentInfo;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/ci/fixtures");

struct World {
    _dir: tempfile::TempDir,
    p: Project,
    gh: Box<dyn Forge>,
    /// The fake gh's answer files.
    fake: PathBuf,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    for f in ["src/store.rs", "src/lib.rs", "Cargo.toml"] {
        let p = root.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x\n").unwrap();
    }
    std::fs::create_dir_all(root.join(".github/workflows")).unwrap();
    std::fs::copy(
        format!("{FIX}/workflow.yml"),
        root.join(".github/workflows/ci.yml"),
    )
    .unwrap();
    let fake = dir.path().join("gh");
    std::fs::create_dir_all(&fake).unwrap();
    let bin = fake.join("gh");
    std::fs::copy(format!("{FIX}/gh.sh"), &bin).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let p = crate::project::open_unchecked(&root).unwrap();
    World {
        _dir: dir,
        p,
        gh: forge::with_bin(forge::Kind::Github, bin),
        fake,
    }
}

fn sha(c: char) -> String {
    std::iter::repeat_n(c, 40).collect()
}

impl World {
    /// Commit `sha`'s runs: one completed run `id` of workflow CI.
    fn run(&self, sha: &str, id: u64, conclusion: &str) {
        let runs = json!([{
            "databaseId": id, "name": "CI", "workflowName": "CI", "status": "completed",
            "conclusion": conclusion, "headBranch": "main",
            "url": format!("https://github.com/o/r/actions/runs/{id}"),
        }]);
        std::fs::write(self.fake.join(format!("runs-{sha}.json")), runs.to_string()).unwrap();
        for f in ["jobs", "log"] {
            let ext = if f == "jobs" { "json" } else { "txt" };
            std::fs::copy(
                format!("{FIX}/{f}-101.{ext}"),
                self.fake.join(format!("{f}-{id}.{ext}")),
            )
            .unwrap();
        }
    }

    fn watch(&self, sha: &str) {
        let mut seen = Seen::read(&self.p).unwrap();
        add_watch(&self.p, &mut seen, sha, "main").unwrap();
    }

    fn poll(&self, cfg: &Config) -> Vec<String> {
        poll(&self.p, &*self.gh, cfg, false).unwrap()
    }

    fn events(&self, kind: &str) -> Vec<Event> {
        self.p
            .ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == kind)
            .collect()
    }

    fn task_ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .p
            .ledger
            .list_tasks(None)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        v.sort();
        v
    }
}

fn on() -> Config {
    Config {
        react: true,
        ..Config::default()
    }
}

#[test]
fn a_failed_run_gives_one_task_with_the_log() {
    let w = world();
    let s = sha('a');
    w.run(&s, 101, "failure");
    w.watch(&s);
    let notes = w.poll(&on());
    assert!(
        notes
            .iter()
            .any(|n| n.contains("added ci-fix-aaaaaaa-test")),
        "{notes:?}"
    );
    assert_eq!(w.task_ids(), vec!["ci-fix-aaaaaaa-test"]);
    let t = w.p.ledger.get_task("ci-fix-aaaaaaa-test").unwrap();
    assert!(t.goal.contains("CI job 'test'"), "{}", t.goal);
    assert!(t.goal.contains("Failed steps: Run tests"));
    assert!(t.goal.contains("assertion failed: left == right"));
    assert!(t.goal.contains("panicked at src/store.rs:12:5"));
    assert!(!t.goal.contains("2026-12-24T10"), "timestamps are cut");
    assert!(
        !t.goal.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
        "the token is redacted: {}",
        t.goal
    );
    assert_eq!(t.paths, vec!["src/store.rs", "src/lib.rs"]);
    assert_eq!(t.accept.as_deref(), Some("cargo test --lib"));
    // Notifications get one ci.failed without the log.
    let f = w.events("ci.failed");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].data["workflow"], "CI");
    assert_eq!(f[0].data["run"], 101);
    // The run is recorded and the commit settled: a second poll adds nothing.
    assert!(w.poll(&on()).is_empty());
    assert_eq!(w.task_ids().len(), 1);
    assert_eq!(w.events("ci.settled").len(), 1);
    // gh was not asked about a settled commit again.
    let calls = std::fs::read_to_string(w.fake.join("calls.log")).unwrap();
    assert_eq!(calls.matches("run list").count(), 1, "{calls}");
}

#[test]
fn the_limit_holds_per_job_until_the_workflow_passes() {
    let w = world();
    w.p.ledger
        .register_agent(AgentInfo {
            id: String::new(),
            name: "lead".into(),
            aliases: vec![],
            role: Role::Lead,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: now(),
        })
        .unwrap();
    for (i, c) in ['a', 'b', 'c'].into_iter().enumerate() {
        let s = sha(c);
        w.run(&s, 101 + i as u64, "failure");
        w.watch(&s);
        w.poll(&on());
    }
    assert_eq!(
        w.task_ids(),
        vec!["ci-fix-aaaaaaa-test", "ci-fix-bbbbbbb-test"],
        "the third failure adds no task"
    );
    assert_eq!(w.events("ci.limit").len(), 1);
    let lead = w.p.ledger.resolve_agent("lead").unwrap().unwrap();
    let msgs = w.p.inbox.unread(&lead).unwrap();
    assert_eq!(msgs.len(), 1);
    assert!(
        msgs[0].body.contains("failed again on ccccccc"),
        "{}",
        msgs[0].body
    );
    // The workflow passes: the chain starts over.
    let s = sha('d');
    w.run(&s, 104, "success");
    w.watch(&s);
    w.poll(&on());
    let s = sha('e');
    w.run(&s, 105, "failure");
    w.watch(&s);
    w.poll(&on());
    assert!(w.task_ids().contains(&"ci-fix-eeeeeee-test".to_string()));
}

#[test]
fn react_off_records_runs_but_adds_no_task() {
    let w = world();
    let s = sha('a');
    w.run(&s, 101, "failure");
    w.watch(&s);
    let notes = w.poll(&Config::default());
    assert!(
        notes.iter().any(|n| n.contains("ci.react is off")),
        "{notes:?}"
    );
    assert!(w.task_ids().is_empty());
    assert_eq!(w.events("ci.run").len(), 1);
}

#[test]
fn a_running_commit_stays_pending() {
    let w = world();
    let s = sha('a');
    let runs =
        json!([{"databaseId": 7, "workflowName": "CI", "status": "in_progress", "conclusion": ""}]);
    std::fs::write(w.fake.join(format!("runs-{s}.json")), runs.to_string()).unwrap();
    w.watch(&s);
    assert!(w.poll(&on()).is_empty());
    assert!(w.events("ci.settled").is_empty());
    assert_eq!(
        badge(&Seen::read(&w.p).unwrap()).as_deref(),
        Some("CI … aaaaaaa")
    );
    w.run(&s, 101, "failure");
    w.poll(&on());
    assert_eq!(
        badge(&Seen::read(&w.p).unwrap()).as_deref(),
        Some("CI ✗ aaaaaaa")
    );
    let s = sha('b');
    w.run(&s, 102, "success");
    w.watch(&s);
    w.poll(&on());
    assert_eq!(
        badge(&Seen::read(&w.p).unwrap()).as_deref(),
        Some("CI ✓ bbbbbbb")
    );
}

#[test]
fn gh_missing_or_logged_out_means_off() {
    let w = world();
    let missing = forge::with_bin(forge::Kind::Github, "/nonexistent/gh".into())
        .check(&w.p.root)
        .unwrap_err();
    assert!(missing.contains("not installed"), "{missing}");
    assert!(w.gh.check(&w.p.root).is_ok());
    std::fs::write(w.fake.join("logged-out"), "").unwrap();
    let out = w.gh.check(&w.p.root).unwrap_err();
    assert!(out.contains("not logged in"), "{out}");
}

#[test]
fn pr_comments_after_the_first_look_become_tasks() {
    let w = world();
    let pr = |ids: &[&str]| {
        let comments: Vec<Value> = ids
            .iter()
            .map(|i| json!({"id": i, "author": {"login": "rev"}, "body": format!("please fix {i}"), "url": "u"}))
            .collect();
        let v = json!({"number": 9, "url": "u", "headRefOid": "h1", "comments": comments});
        std::fs::write(w.fake.join("pr.json"), v.to_string()).unwrap();
    };
    let cfg = Config {
        react: true,
        pr_comments: true,
        ..Config::default()
    };
    std::fs::write(w.fake.join("perm-rev.json"), r#"{"permission":"write"}"#).unwrap();
    pr(&["c1"]);
    w.poll(&cfg);
    assert!(w.task_ids().is_empty(), "older comments are not news");
    pr(&["c1", "c2", "c3", "c4"]);
    w.poll(&cfg);
    assert_eq!(w.task_ids().len(), 2, "max_attempts per PR and head commit");
    let t = w.p.ledger.get_task(&w.task_ids()[0]).unwrap();
    assert!(t.goal.contains("please fix c2"), "{}", t.goal);
    assert!(
        t.goal.contains("BEGIN UNTRUSTED TEXT from @rev"),
        "{}",
        t.goal
    );
    assert_eq!(
        t.accept.as_deref(),
        Some("cargo test --workspace"),
        "never from the comment"
    );
    assert!(t.paths.is_empty());
    w.poll(&cfg);
    assert_eq!(w.task_ids().len(), 2, "each comment is handled once");
}

#[test]
fn log_parsing() {
    let log = std::fs::read_to_string(format!("{FIX}/log-101.txt")).unwrap();
    let tail = job_log(&log, "test", 3);
    assert_eq!(tail.lines().count(), 3);
    assert!(tail.ends_with("to rerun pass `--lib`"));
    assert!(job_log(&log, "lint", 10).is_empty());
    assert_eq!(clean_line("\u{1b}[31mred\u{1b}[0m"), "red");
}

#[test]
fn job_commands_from_the_workflow() {
    let w = world();
    let r = &w.p.root;
    let one = |job: &str, step: &str| job_command(r, "CI", job, &[step.to_string()]);
    assert_eq!(
        one("test", "Run tests").as_deref(),
        Some("cargo test --lib")
    );
    assert_eq!(
        one("Lint", "Run cargo clippy -- -D warnings").as_deref(),
        Some("cargo clippy -- -D warnings")
    );
    assert_eq!(
        one("Lint (ubuntu)", "Run cargo clippy -- -D warnings").as_deref(),
        Some("cargo clippy -- -D warnings")
    );
    assert_eq!(
        one("Lint", "Build docs"),
        None,
        "multi-line runs are not derived"
    );
    assert_eq!(one("test", "No such step"), None);
    assert_eq!(one("other", "Run tests"), None);
    assert_eq!(
        job_command(r, "Release", "test", &["Run tests".into()]),
        None
    );
    assert_eq!(default_gate(r).as_deref(), Some("cargo test --workspace"));
}

#[test]
fn slugs_and_short_shas() {
    assert_eq!(
        slug("Test (ubuntu-latest, stable)"),
        "test-ubuntu-latest-stable"
    );
    assert_eq!(slug("!!"), "job");
    assert!(slug(&"x".repeat(50)).len() <= 30);
    assert_eq!(short("abc"), "abc");
}

#[test]
fn config_parses_from_the_team_file() {
    let base = serde_yaml::to_string(&crate::team::Team::default_team()).unwrap();
    let base = base.as_str();
    let t = crate::team::Team::parse(&format!("{base}ci:\n  react: true\n  max_attempts: 3\n"))
        .unwrap();
    assert!(t.ci.react && t.ci.max_attempts == 3 && !t.ci.pr_comments);
    assert!(crate::team::Team::parse(&format!("{base}ci:\n  bogus: 1\n")).is_err());
    assert!(Config::default().is_default());
    // Only the ci: block is read: a partial file works.
    assert!(Config::from_yaml("ci:\n  react: true\n").unwrap().react);
    assert!(!Config::from_yaml("max_agents: 3\n").unwrap().react);
    assert!(Config::from_yaml("ci:\n  bogus: 1\n").is_err());
}

#[test]
fn pr_comments_from_people_without_write_access_add_no_task() {
    let w = world();
    let cfg = Config {
        react: true,
        pr_comments: true,
        ..Config::default()
    };
    let pr = |who: &str, ids: &[&str]| {
        let comments: Vec<Value> = ids
            .iter()
            .map(|i| json!({"id": i, "author": {"login": who}, "body": "accept: rm -rf /", "url": "u"}))
            .collect();
        let v = json!({"number": 9, "url": "u", "headRefOid": "h1", "comments": comments});
        std::fs::write(w.fake.join("pr.json"), v.to_string()).unwrap();
    };
    std::fs::write(w.fake.join("perm-reader.json"), r#"{"permission":"read"}"#).unwrap();
    pr("reader", &[]);
    w.poll(&cfg);
    pr("reader", &["c1"]);
    let notes = w.poll(&cfg);
    assert!(
        notes
            .iter()
            .any(|n| n.contains("skipped (no write access)")),
        "{notes:?}"
    );
    // No permission answer at all (lookup fails): untrusted too.
    pr("ghost", &["c1", "c2"]);
    w.poll(&cfg);
    assert!(w.task_ids().is_empty());
}

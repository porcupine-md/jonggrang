//! Forge detection, the GitLab mapping, and GitLab end to end against a
//! fake glab (fixtures/glab.sh): a failed pipeline gives a fix task,
//! issues, notes and close, the permission check, a missing CLI.
use super::gitlab::*;
use super::*;
use jg_proto::Ledger;
use std::os::unix::fs::PermissionsExt;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/forge/fixtures");

#[test]
fn hosts_from_remote_urls() {
    let h = |u: &str| host_of(u);
    assert_eq!(
        h("https://github.com/o/r.git").as_deref(),
        Some("github.com")
    );
    assert_eq!(h("git@gitlab.com:g/p.git").as_deref(), Some("gitlab.com"));
    assert_eq!(
        h("ssh://git@git.corp.example:2222/g/p.git").as_deref(),
        Some("git.corp.example")
    );
    assert_eq!(
        h("https://user:tok@GitLab.Example.org/g/p").as_deref(),
        Some("gitlab.example.org")
    );
    assert_eq!(h("/srv/git/p.git"), None);
}

#[test]
fn kind_from_host() {
    let none: Vec<String> = vec![];
    assert_eq!(kind_for_host("github.com", &none, &none), Kind::Github);
    assert_eq!(kind_for_host("gitlab.com", &none, &none), Kind::Gitlab);
    assert_eq!(
        kind_for_host("gitlab.corp.example", &none, &none),
        Kind::Gitlab
    );
    assert_eq!(
        kind_for_host("git.corp.example", &none, &none),
        Kind::Github
    );
    let glab = vec!["git.corp.example".to_string()];
    assert_eq!(
        kind_for_host("git.corp.example", &none, &glab),
        Kind::Gitlab
    );
    let gh = vec!["ghe.corp.example".to_string()];
    assert_eq!(kind_for_host("ghe.corp.example", &gh, &glab), Kind::Github);
}

#[test]
fn cli_config_hosts() {
    let glab = "git_protocol: ssh\nhosts:\n  gitlab.com:\n    token: x\n  Git.Corp.Example:\n    api_host: git.corp.example\n";
    assert_eq!(hosts_in(glab, true), vec!["gitlab.com", "git.corp.example"]);
    let gh = "github.com:\n  user: me\nghe.corp.example:\n  user: me\n";
    assert_eq!(hosts_in(gh, false), vec!["github.com", "ghe.corp.example"]);
    assert!(hosts_in("::not yaml", true).is_empty());
}

#[test]
fn forge_key_in_the_team_file() {
    assert_eq!(from_yaml("forge: gitlab\n"), Some(Kind::Gitlab));
    assert_eq!(
        from_yaml("forge: github\nmax_agents: 3\n"),
        Some(Kind::Github)
    );
    assert_eq!(from_yaml("max_agents: 3\n"), None);
    assert_eq!(from_yaml("forge: bitbucket\n"), None);
}

#[test]
fn detect_from_origin_and_override() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .unwrap()
            .success())
    };
    git(&["init", "-q"]);
    assert_eq!(detect(root), Kind::Github, "no remote: GitHub");
    git(&["remote", "add", "origin", "git@gitlab.com:g/p.git"]);
    assert_eq!(detect(root), Kind::Gitlab);
    std::fs::write(root.join("jonggrang.yaml"), "forge: github\n").unwrap();
    assert_eq!(detect(root), Kind::Github, "forge: wins");
}

#[test]
fn gitlab_mapping() {
    assert_eq!(
        pipeline_state("failed"),
        ("completed".into(), "failure".into())
    );
    assert_eq!(pipeline_state("running"), ("running".into(), String::new()));
    assert_eq!(pipeline_state("canceled").1, "cancelled");
    let r = pipeline_run(&serde_json::json!({
        "id": 55, "status": "failed", "ref": "main", "web_url": "https://gl/p/-/pipelines/55"
    }));
    assert!(r.failed());
    assert_eq!(r.workflow(), PIPELINE);
    assert_eq!(r.head_branch, "main");
    let j = pipeline_job(
        &serde_json::json!({"id": 7, "name": "test", "stage": "verify", "status": "failed"}),
    );
    assert_eq!(j.failed_steps(), vec!["verify"]);
    assert_eq!(j.id, 7);
    assert_eq!(
        clean_trace("\u{1b}[0Ksection_start:1700:step_script\r\u{1b}[0K\u{1b}[32;1m$ cargo test\u{1b}[0;m\nold\rnew line\n\n"),
        "$ cargo test\nnew line"
    );
    assert_eq!(
        issue_iid("https://gitlab.com/g/p/-/issues/12").as_deref(),
        Some("12")
    );
    assert_eq!(
        issue_iid("https://gitlab.com/g/p/-/issues/12#note_3").as_deref(),
        Some("12")
    );
    assert_eq!(issue_iid("https://gitlab.com/g/p/-/issues/"), None);
    assert_eq!(
        issue_params(
            "label:jonggrang label:bug is:closed fix login author:ann",
            50
        ),
        "state=closed&per_page=50&labels=jonggrang,bug&search=fix%20login&author_username=ann"
    );
    assert_eq!(issue_params("", 500), "state=opened&per_page=100");
}

#[test]
fn gitlab_ci_command() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".gitlab-ci.yml"),
        "stages: [verify]\ntest:\n  stage: verify\n  before_script:\n    - make deps\n  script:\n    - cargo test --lib\nlint:\n  script: cargo clippy\nenvy:\n  script:\n    - make build REV=$CI_COMMIT_SHA\n",
    )
    .unwrap();
    let r = dir.path();
    assert_eq!(
        ci_command(r, "test").as_deref(),
        Some("make deps && cargo test --lib")
    );
    assert_eq!(
        ci_command(r, "test 2/3").as_deref(),
        Some("make deps && cargo test --lib")
    );
    assert_eq!(ci_command(r, "lint").as_deref(), Some("cargo clippy"));
    assert_eq!(ci_command(r, "envy"), None, "variables are not derived");
    assert_eq!(ci_command(r, "nope"), None);
}

/// A project on GitLab with a fake glab (its answers under `fake/api/`).
struct World {
    _dir: tempfile::TempDir,
    p: crate::project::Project,
    fg: Box<dyn Forge>,
    fake: PathBuf,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    for f in ["src/store.rs", "Cargo.toml"] {
        let p = root.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x\n").unwrap();
    }
    std::fs::write(
        root.join(".gitlab-ci.yml"),
        "test:\n  stage: verify\n  script:\n    - cargo test --lib\n",
    )
    .unwrap();
    let fake = dir.path().join("glab");
    std::fs::create_dir_all(fake.join("api")).unwrap();
    let bin = fake.join("glab");
    std::fs::copy(format!("{FIX}/glab.sh"), &bin).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let p = crate::project::open_unchecked(&root).unwrap();
    World {
        _dir: dir,
        p,
        fg: with_bin(Kind::Gitlab, bin),
        fake,
    }
}

impl World {
    /// What `glab api <path>` answers.
    fn api(&self, path: &str, body: &str) {
        let name: String = path
            .chars()
            .map(|c| if "/?&=:".contains(c) { '_' } else { c })
            .collect();
        let ext = if body.trim_start().starts_with(['[', '{']) {
            "json"
        } else {
            "txt"
        };
        std::fs::write(self.fake.join("api").join(format!("{name}.{ext}")), body).unwrap();
    }
    fn calls(&self) -> String {
        std::fs::read_to_string(self.fake.join("calls.log")).unwrap_or_default()
    }
}

const SHA: &str = "abcdef1234567890abcdef1234567890abcdef12";

#[test]
fn a_failed_pipeline_gives_a_fix_task() {
    let w = world();
    w.api(
        &format!("projects/:id/pipelines?sha={SHA}&per_page=50"),
        r#"[{"id": 900, "status": "failed", "ref": "main", "web_url": "https://gitlab.com/g/p/-/pipelines/900"}]"#,
    );
    w.api(
        "projects/:id/pipelines/900/jobs?per_page=100",
        r#"[{"id": 31, "name": "test", "stage": "verify", "status": "failed"},
            {"id": 32, "name": "lint", "stage": "verify", "status": "success"}]"#,
    );
    w.api(
        "projects/:id/jobs/31/trace",
        "\u{1b}[0Ksection_start:1:step_script\r\u{1b}[0K$ cargo test --lib\nthread 'adds' panicked at src/store.rs:3:9\nexport GITLAB_TOKEN=glpat-abcdefghijklmnopqrst\nassertion failed\n",
    );
    let mut seen = crate::ci::Seen::read(&w.p).unwrap();
    crate::ci::add_watch(&w.p, &mut seen, SHA, "main").unwrap();
    let cfg = crate::ci::Config {
        react: true,
        ..Default::default()
    };
    let notes = crate::ci::poll(&w.p, &*w.fg, &cfg, false).unwrap();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("added ci-fix-abcdef1-test")),
        "{notes:?}"
    );
    let t = w.p.ledger.get_task("ci-fix-abcdef1-test").unwrap();
    assert!(t.goal.contains("workflow 'pipeline'"), "{}", t.goal);
    assert!(t.goal.contains("Failed steps: verify"));
    assert!(t.goal.contains("panicked at src/store.rs:3:9"));
    assert!(!t.goal.contains("section_start"), "{}", t.goal);
    assert!(t.goal.contains("$ cargo test --lib"));
    assert!(!t.goal.contains("glpat-abcdefghijklmnopqrst"), "{}", t.goal);
    assert_eq!(t.paths, vec!["src/store.rs"]);
    assert_eq!(t.accept.as_deref(), Some("cargo test --lib"));
    assert!(w.calls().contains("api projects/:id/jobs/31/trace"));
    assert!(!w.calls().contains("jobs/32/trace"), "only failed jobs");
}

#[test]
fn gitlab_token_in_a_trace_is_redacted() {
    // glpat- tokens: make sure the redaction covers what GitLab prints.
    let red = crate::ci::redact("export GITLAB_TOKEN=glpat-abcdefghijklmnopqrst done");
    assert!(red.contains("done"));
    assert!(!red.contains("glpat-abcdefghijklmnopqrst"), "{red}");
    assert!(red.contains("<REDACTED>"), "{red}");
}

#[test]
fn issues_notes_close_and_permission() {
    let w = world();
    w.api(
        "projects/:id/issues?state=opened&per_page=100&labels=jonggrang",
        r#"[{"iid": 4, "title": "Fix login", "description": "It breaks.\naccept: make test",
             "web_url": "https://gitlab.com/g/p/-/issues/4", "author": {"username": "ann"}}]"#,
    );
    let issues = w.fg.issues(&w.p.root, "label:jonggrang", 100).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 4);
    assert_eq!(issues[0].login(), "ann");
    assert!(issues[0].body.contains("accept: make test"));
    w.fg.comment(&w.p.root, "https://gitlab.com/g/p/-/issues/4", "done")
        .unwrap();
    w.fg.close(&w.p.root, "https://gitlab.com/g/p/-/issues/4")
        .unwrap();
    let calls = w.calls();
    assert!(calls.contains("issue note 4 -m done"), "{calls}");
    assert!(calls.contains("issue close 4"), "{calls}");
    // ann is a Developer (30): write. bob is a Reporter (20). eve is no member.
    w.api("users?username=ann", r#"[{"id": 11, "username": "ann"}]"#);
    w.api("projects/:id/members/all/11", r#"{"access_level": 30}"#);
    w.api("users?username=bob", r#"[{"id": 12, "username": "bob"}]"#);
    w.api("projects/:id/members/all/12", r#"{"access_level": 20}"#);
    w.api("users?username=eve", r#"[{"id": 13, "username": "eve"}]"#);
    assert!(w.fg.can_write(&w.p.root, "ann"));
    assert!(!w.fg.can_write(&w.p.root, "bob"));
    assert!(
        !w.fg.can_write(&w.p.root, "eve"),
        "a failed member lookup is untrusted"
    );
    assert!(
        !w.fg.can_write(&w.p.root, "nobody"),
        "a failed user lookup is untrusted"
    );
}

#[test]
fn a_missing_or_logged_out_glab_is_off() {
    let w = world();
    assert!(w.fg.check(&w.p.root).is_ok());
    std::fs::write(w.fake.join("logged-out"), "").unwrap();
    let e = w.fg.check(&w.p.root).unwrap_err();
    assert!(e.contains("glab is not logged in"), "{e}");
    let e = with_bin(Kind::Gitlab, "/nonexistent/glab".into())
        .check(&w.p.root)
        .unwrap_err();
    assert!(e.contains("glab is not installed"), "{e}");
}

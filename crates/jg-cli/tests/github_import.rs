//! `task import --github` with a fake `gh` on PATH: import, idempotency,
//! the `paths:` / `accept:` lines, the default gate, and the comment (and
//! close, only when configured) once the task is done or cancelled.
#![cfg(unix)]
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

const FAKE_GH: &str = r#"#!/bin/sh
# One line per call, arguments separated by " | ".
out=""
for a in "$@"; do out="$out$a | "; done
printf '%s\n' "$out" | tr '\n' ' ' >> "$GH_LOG"
printf '\n' >> "$GH_LOG"
if [ "$1 $2" = "issue list" ]; then cat "$GH_ISSUES"; fi
exit 0
"#;

struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn root(&self) -> &Path {
        self.dir.path()
    }
    fn bin(&self) -> PathBuf {
        self.root().join(".fakebin")
    }
    fn log(&self) -> PathBuf {
        self.root().join(".gh.log")
    }
    fn issues(&self) -> PathBuf {
        self.root().join(".gh-issues.json")
    }

    /// `jonggrang args` with `JG_AGENT=agent` (None: a human), the fake gh
    /// first on PATH.
    fn run(&self, agent: Option<&str>, args: &[&str]) -> Output {
        let root = self.root();
        let path = format!(
            "{}:{}",
            self.bin().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut c = Command::new(BIN);
        c.args(args)
            .current_dir(root)
            .env("PATH", path)
            .env("GH_LOG", self.log())
            .env("GH_ISSUES", self.issues())
            .env("JG_ROOT", root)
            .env("NO_COLOR", "1")
            .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
            .env_remove("JG_AGENT")
            .env_remove("JG_ROLE")
            .env_remove("CANDI_SESSION")
            .env_remove("CANDI_PANE_ID");
        if let Some(a) = agent {
            c.env("JG_AGENT", a);
        }
        c.output().unwrap()
    }

    fn must(&self, agent: Option<&str>, args: &[&str]) -> String {
        let o = self.run(agent, args);
        assert!(
            o.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut a = vec!["--json"];
        a.extend_from_slice(args);
        serde_json::from_str(&self.must(None, &a)).unwrap()
    }

    fn gh_calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.log())
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(String::from)
            .collect()
    }

    fn set_issues(&self, v: Value) {
        std::fs::write(self.issues(), v.to_string()).unwrap();
    }

    /// Append `yaml` to the team file the project uses.
    fn team_extra(&self, yaml: &str) {
        let f = self.root().join("jonggrang.yaml");
        let mut s = std::fs::read_to_string(&f).unwrap_or_default();
        s.push('\n');
        s.push_str(yaml);
        std::fs::write(&f, s).unwrap();
    }
}

fn git(root: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// A git project with worker w1, a fake gh, two issues, and a team file
/// with `defaults: {accept: "true"}` plus `extra`.
fn world(extra: &str) -> World {
    let w = World {
        dir: tempfile::tempdir().unwrap(),
    };
    let root = w.root();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "user.email", "t@example.invalid"]);
    std::fs::write(
        root.join(".gitignore"),
        ".fakebin/\n.gh.log\n.gh-issues.json\n",
    )
    .unwrap();
    git(root, &["add", ".gitignore"]);
    git(root, &["commit", "-q", "-m", "init"]);
    std::fs::create_dir_all(w.bin()).unwrap();
    let gh = w.bin().join("gh");
    std::fs::write(&gh, FAKE_GH).unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    w.must(None, &["up", "--no-start"]);
    w.must(
        None,
        &[
            "agent", "register", "--name", "w1", "--role", "worker", "--kind", "claude",
        ],
    );
    assert!(
        root.join("jonggrang.yaml").is_file(),
        "up --no-start writes jonggrang.yaml"
    );
    w.team_extra(&format!("defaults:\n  accept: \"true\"\n{extra}"));
    w.set_issues(serde_json::json!([
        {
            "number": 1,
            "title": "Fix the login page",
            "body": "The button is broken.\n\npaths: src/**, docs/login.md\naccept: `test -f src/a.rs`\n",
            "url": "https://github.com/o/r/issues/1"
        },
        {
            "number": 2,
            "title": "Write the README",
            "body": "Say what it does.",
            "url": "https://github.com/o/r/issues/2"
        }
    ]));
    w
}

const T1: &str = "gh-1-fix-the-login-page";
const T2: &str = "gh-2-write-the-readme";

#[test]
fn import_reads_paths_accept_and_the_default_gate() {
    let w = world("");
    let v = w.json(&["task", "import", "--github"]);
    let added: Vec<&str> = v["added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(added, vec![T1, T2], "{v}");
    let calls = w.gh_calls();
    assert!(
        calls[0].contains("issue | list |")
            && calls[0].contains("--search | is:open label:jonggrang |"),
        "{calls:?}"
    );

    let t1 = w.json(&["task", "get", T1]);
    assert_eq!(t1["title"], "Fix the login page");
    assert_eq!(t1["paths"], serde_json::json!(["src/**", "docs/login.md"]));
    assert_eq!(t1["accept"], "test -f src/a.rs");
    let goal = t1["goal"].as_str().unwrap();
    assert!(goal.starts_with("The button is broken."), "{goal}");
    assert!(
        goal.ends_with("GitHub issue: https://github.com/o/r/issues/1"),
        "{goal}"
    );

    let t2 = w.json(&["task", "get", T2]);
    assert_eq!(t2["paths"], serde_json::json!([]));
    assert_eq!(t2["accept"], "true", "the defaults.accept gate");
}

#[test]
fn reimport_skips_and_dry_run_adds_nothing() {
    let w = world("");
    let v = w.json(&["task", "import", "--github", "label:agent", "--dry-run"]);
    assert_eq!(v["would_add"].as_array().unwrap().len(), 2, "{v}");
    assert!(w.gh_calls()[0].contains("--search | label:agent |"));
    assert!(w.run(None, &["task", "get", T1]).status.code() != Some(0));

    w.json(&["task", "import", "--github"]);
    let v = w.json(&["task", "import", "--github"]);
    assert_eq!(v["added"], serde_json::json!([]), "{v}");
    assert_eq!(v["skipped"].as_array().unwrap().len(), 2, "{v}");
    // Skipped by URL even when the title (and so the id) changed.
    w.set_issues(serde_json::json!([{
        "number": 1, "title": "Renamed", "body": "", "url": "https://github.com/o/r/issues/1"
    }]));
    let v = w.json(&["task", "import", "--github", "--dry-run"]);
    assert_eq!(v["would_add"], serde_json::json!([]), "{v}");
    // A plan file still imports.
    std::fs::write(
        w.root().join("plan.yaml"),
        "tasks:\n  - id: p1\n    title: From a plan\n",
    )
    .unwrap();
    let v = w.json(&["task", "import", "plan.yaml"]);
    assert_eq!(v["added"][0]["id"], "p1", "{v}");
}

/// w1 claims T1, writes src/a.rs (its gate checks it) and finishes it.
fn finish_t1(w: &World) {
    let claimed = w.json(&["task", "next", "--agent", "w1"]);
    assert_eq!(claimed["id"], T1, "{claimed}");
    std::fs::create_dir_all(w.root().join("src")).unwrap();
    std::fs::write(w.root().join("src/a.rs"), "fn main() {}\n").unwrap();
    w.must(
        Some("w1"),
        &["task", "done", "--what", "Fixed the login button."],
    );
}

#[test]
fn done_comments_with_the_commit_and_does_not_close_by_default() {
    let w = world("");
    w.json(&["task", "import", "--github"]);
    finish_t1(&w);
    let sha = String::from_utf8(
        Command::new("git")
            .args(["rev-parse", "--short", "HEAD"])
            .current_dir(w.root())
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let calls = w.gh_calls();
    let comments: Vec<&String> = calls
        .iter()
        .filter(|c| c.contains("issue | comment |"))
        .collect();
    assert_eq!(comments.len(), 1, "{calls:?}");
    let c = comments[0];
    assert!(c.contains("https://github.com/o/r/issues/1"), "{c}");
    assert!(c.contains(&format!("`{T1}` is done")), "{c}");
    assert!(c.contains(sha.trim()), "commit {sha} in {c}");
    assert!(c.contains("Summary: Fixed the login button."), "{c}");
    assert!(
        !calls.iter().any(|c| c.contains("issue | close |")),
        "{calls:?}"
    );

    // Reported once: a later CLI call does not comment again.
    w.must(None, &["task", "cancel", T2, "--reason", "not needed"]);
    let calls = w.gh_calls();
    let comments: Vec<&String> = calls
        .iter()
        .filter(|c| c.contains("issue | comment |"))
        .collect();
    assert_eq!(comments.len(), 2, "{calls:?}");
    assert!(comments[1].contains("issues/2"), "{calls:?}");
    assert!(comments[1].contains("cancelled: not needed"), "{calls:?}");
}

#[test]
fn done_closes_the_issue_when_configured() {
    let w = world("github:\n  close_issues: true\n");
    w.json(&["task", "import", "--github"]);
    finish_t1(&w);
    let calls = w.gh_calls();
    assert!(
        calls
            .iter()
            .any(|c| c.contains("issue | close | https://github.com/o/r/issues/1 |")),
        "{calls:?}"
    );
    // A cancel comments but never closes.
    w.must(None, &["task", "cancel", T2, "--reason", "dup"]);
    let calls = w.gh_calls();
    assert!(!calls
        .iter()
        .any(|c| c.contains("close | https://github.com/o/r/issues/2")));
}

#[test]
fn a_failing_gh_only_warns() {
    let w = world("");
    w.json(&["task", "import", "--github"]);
    std::fs::write(
        w.bin().join("gh"),
        "#!/bin/sh\necho 'gh: not logged in' >&2\nexit 1\n",
    )
    .unwrap();
    let o = w.run(None, &["task", "cancel", T2, "--reason", "x"]);
    assert!(o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("warning: github:") && err.contains("not logged in"),
        "{err}"
    );
}

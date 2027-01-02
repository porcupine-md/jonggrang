//! `jonggrang issues` with fake `gh` and `glab` on PATH: list and show (both
//! forges), the one-line fix when the CLI is missing or logged out, pickup
//! (branch team, comment, assign, the goal in the lead's inbox, a second
//! pickup refused) and pr (refused until the branch's tasks are done, then
//! push, open the pull request and comment its link).
#![cfg(unix)]
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod common;

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

/// gh: logs every call (args joined by " | ") to $FAKE/gh.log and answers
/// from files in $FAKE.
const FAKE_GH: &str = r#"#!/bin/sh
d="$FAKE"
out=""
for a in "$@"; do out="$out$a | "; done
printf '%s\n' "$out" | tr '\n' ' ' >> "$d/gh.log"; printf '\n' >> "$d/gh.log"
case "$1 $2" in
  "--version "*) echo "gh version 2.60.0 (fake)" ;;
  "auth status") [ -f "$d/logged-out" ] && { echo "not logged in" >&2; exit 1; }; echo ok ;;
  "issue list") cat "$d/list.json" ;;
  "issue view") cat "$d/issue-$3.json" ;;
  "issue comment"|"issue edit") ;;
  "pr create") echo "https://github.com/acme/todo/pull/99" ;;
  "api "*)
    login=$(printf '%s' "$2" | sed 's#.*/collaborators/##; s#/permission$##')
    if [ "$login" = "maint" ]; then echo '{"permission":"write"}'; exit 0; fi
    echo "gh: Not Found (HTTP 404)" >&2; exit 1 ;;
  *) echo "fake gh: $*" >&2; exit 2 ;;
esac
"#;

/// glab: answers `api` paths from files in $FAKE.
const FAKE_GLAB: &str = r#"#!/bin/sh
d="$FAKE"
echo "$*" >> "$d/glab.log"
case "$1 $2" in
  "--version "*) echo "glab 1.50.0 (fake)" ;;
  "auth status") echo ok ;;
  "api projects/:id/issues?"*) cat "$d/gl-list.json" ;;
  "api projects/:id/issues/3/notes"*) cat "$d/gl-notes.json" ;;
  "api projects/:id/issues/3") cat "$d/gl-issue.json" ;;
  "api projects/:id/issues/12") echo '{"iid":12,"title":"T","state":"opened","author":{"username":"maint"}}' ;;
  "api projects/:id/issues/12/notes"*) echo '[]' ;;
  "api -X") echo '{"web_url":"https://gitlab.com/o/r/-/merge_requests/9"}' ;;
  *) echo "fake glab: $*" >&2; exit 2 ;;
esac
"#;

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

struct World {
    _t: tempfile::TempDir,
    base: PathBuf,
    repo: PathBuf,
    /// Fake CLIs and their answers.
    fake: PathBuf,
}

impl World {
    fn bin(&self) -> PathBuf {
        self.fake.join("bin")
    }

    /// `jonggrang args` in `cwd` as the human, fakes first on PATH (`path`
    /// replaces the rest of PATH when given).
    fn run_in(&self, cwd: &Path, path: Option<&str>, args: &[&str]) -> Output {
        let rest = path
            .map(String::from)
            .unwrap_or_else(|| std::env::var("PATH").unwrap_or_default());
        let home = self.base.join("home");
        Command::new(BIN)
            .args(args)
            .current_dir(cwd)
            .env("PATH", format!("{}:{rest}", self.bin().display()))
            .env("FAKE", &self.fake)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("NO_COLOR", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .env("CANDI_SOCKET_PATH", self.base.join("no-candi.sock"))
            .env_remove("JG_ROOT")
            .env_remove("JG_AGENT")
            .env_remove("JG_ROLE")
            .env_remove("CANDI_SESSION")
            .env_remove("CANDI_PANE_ID")
            .stdin(Stdio::null())
            .output()
            .expect("spawn jonggrang")
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_in(&self.repo, None, args)
    }

    fn json(&self, args: &[&str]) -> (bool, Value) {
        let mut a = vec!["--json"];
        a.extend_from_slice(args);
        let o = self.run(&a);
        let v = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
            panic!(
                "{a:?}: {e}\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
        });
        (o.status.success(), v)
    }

    fn gh_calls(&self) -> String {
        std::fs::read_to_string(self.fake.join("gh.log")).unwrap_or_default()
    }

    fn write(&self, name: &str, v: Value) {
        std::fs::write(self.fake.join(name), v.to_string()).unwrap();
    }
}

fn ok(o: &Output) -> String {
    assert!(
        o.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn script(path: &Path, text: &str) {
    jg_core::testexec::write_executable(path, text);
}

/// A jonggrang project pushed to a bare `remote.git`, fake gh and glab,
/// issue #12 (by `maint`, who has write access) and #5 (by `rando`).
fn world() -> World {
    let t = common::short_tempdir();
    let base = t.path().canonicalize().unwrap();
    let fake = base.join("fake");
    std::fs::create_dir_all(fake.join("bin")).unwrap();
    script(&fake.join("bin/gh"), FAKE_GH);
    script(&fake.join("bin/glab"), FAKE_GLAB);
    let remote = base.join("remote.git");
    git(&base, &["init", "-q", "--bare", remote.to_str().unwrap()]);
    let repo = base.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    let w = World {
        _t: t,
        base,
        repo,
        fake,
    };
    ok(&w.run(&["up", "--no-start", "--no-interactive"]));
    git(&w.repo, &["add", "-A"]);
    git(&w.repo, &["commit", "-q", "-m", "jonggrang"]);
    git(&w.repo, &["push", "-q"]);
    w.write(
        "list.json",
        json!([
            {"number": 12, "title": "Keep the password on a failed login",
             "url": "https://github.com/acme/todo/issues/12",
             "labels": [{"name": "bug"}], "assignees": [],
             "author": {"login": "maint"}, "createdAt": "2026-12-24T10:00:00Z",
             "comments": [{}]},
            {"number": 5, "title": "Dark mode",
             "url": "https://github.com/acme/todo/issues/5",
             "labels": [], "assignees": [{"login": "dewi"}],
             "author": {"login": "rando"}, "createdAt": "2026-12-20T10:00:00Z",
             "comments": []}
        ]),
    );
    w.write(
        "issue-12.json",
        json!({"number": 12, "title": "Keep the password on a failed login",
               "body": "The field is empty after a wrong password.\naccept: true",
               "url": "https://github.com/acme/todo/issues/12", "state": "OPEN",
               "author": {"login": "maint"}, "createdAt": "2026-12-24T10:00:00Z",
               "labels": [{"name": "bug"}], "assignees": [],
               "comments": [{"author": {"login": "dewi"}, "body": "Seen it too.",
                             "createdAt": "2026-12-24T11:00:00Z"}]}),
    );
    w.write(
        "issue-5.json",
        json!({"number": 5, "title": "Dark mode", "body": "Please.",
               "url": "https://github.com/acme/todo/issues/5", "state": "CLOSED",
               "author": {"login": "rando"}, "comments": []}),
    );
    w
}

#[test]
fn list_and_show_with_gh() {
    let w = world();
    let (ok, v) = w.json(&["issues", "list"]);
    assert!(ok, "{v}");
    assert_eq!(v["forge"], "github");
    let issues = v["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0]["number"], 12);
    assert_eq!(issues[0]["labels"], json!(["bug"]));
    assert_eq!(issues[0]["comments"], 1);
    assert_eq!(issues[1]["assignees"], json!(["dewi"]));
    assert!(issues[0].get("picked").is_none());
    assert!(
        w.gh_calls().contains("issue | list | --state | open |"),
        "{}",
        w.gh_calls()
    );
    let (ok, v) = w.json(&["issues", "show", "12"]);
    assert!(ok, "{v}");
    assert_eq!(v["issue"]["state"], "open");
    assert_eq!(v["issue"]["comments"][0]["body"], "Seen it too.");
    // Plain output too.
    let out = String::from_utf8_lossy(&w.run(&["issues", "list"]).stdout).into_owned();
    assert!(out.contains("#12") && out.contains("[bug]"), "{out}");
}

#[test]
fn list_and_show_with_glab() {
    let w = world();
    std::fs::write(w.repo.join("jonggrang.yaml"), {
        let s = std::fs::read_to_string(w.repo.join("jonggrang.yaml")).unwrap();
        format!("{s}\nforge: gitlab\n")
    })
    .unwrap();
    w.write(
        "gl-list.json",
        json!([{"iid": 3, "title": "Dark mode", "web_url": "https://gitlab.com/o/r/-/issues/3",
                "labels": ["ui"], "assignees": [], "author": {"username": "sari"},
                "created_at": "2026-12-24T10:00:00.000Z", "user_notes_count": 2}]),
    );
    w.write(
        "gl-issue.json",
        json!({"iid": 3, "title": "Dark mode", "description": "Please add it.",
               "state": "opened", "web_url": "https://gitlab.com/o/r/-/issues/3",
               "author": {"username": "sari"}}),
    );
    w.write(
        "gl-notes.json",
        json!([{"author": {"username": "bot"}, "body": "added ~ui", "system": true},
               {"author": {"username": "budi"}, "body": "Yes please", "system": false}]),
    );
    let (ok, v) = w.json(&["issues", "list"]);
    assert!(ok, "{v}");
    assert_eq!(v["forge"], "gitlab");
    assert_eq!(v["issues"][0]["number"], 3);
    assert_eq!(v["issues"][0]["comments"], 2);
    let (ok, v) = w.json(&["issues", "show", "3"]);
    assert!(ok, "{v}");
    assert_eq!(v["issue"]["body"], "Please add it.");
    assert_eq!(v["issue"]["comments"].as_array().unwrap().len(), 1);
}

#[test]
fn no_cli_or_no_login_is_one_line_with_the_fix() {
    let w = world();
    std::fs::write(w.fake.join("logged-out"), "").unwrap();
    let (ok, v) = w.json(&["issues", "list"]);
    assert!(!ok);
    let e = v["error"].as_str().unwrap();
    assert!(
        e.contains("gh is not logged in") && e.contains("gh auth login"),
        "{e}"
    );
    // No glab at all: PATH holds only git (and the fakes, without glab).
    std::fs::remove_file(w.bin().join("glab")).unwrap();
    let only_git = w.base.join("gitonly");
    std::fs::create_dir_all(&only_git).unwrap();
    let real_git = String::from_utf8(
        Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    std::os::unix::fs::symlink(real_git.trim(), only_git.join("git")).unwrap();
    std::fs::write(
        w.repo.join("jonggrang.yaml"),
        format!(
            "{}\nforge: gitlab\n",
            std::fs::read_to_string(w.repo.join("jonggrang.yaml")).unwrap()
        ),
    )
    .unwrap();
    let o = w.run_in(
        &w.repo,
        Some(only_git.to_str().unwrap()),
        &["--json", "issues", "list"],
    );
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let e = v["error"].as_str().unwrap();
    assert!(
        e.contains("glab is not installed") && e.contains("glab auth login"),
        "{e}"
    );
}

#[test]
fn pickup_makes_a_branch_team_comments_and_sends_the_goal_to_its_lead() {
    let w = world();
    let (ok, v) = w.json(&["issues", "pickup", "12", "--no-team"]);
    assert!(ok, "{v}");
    let branch = v["branch"].as_str().unwrap().to_string();
    assert_eq!(branch, "issue-12-keep-the-password-on-a");
    let wt = w.base.join("repo.clones").join(&branch);
    assert!(wt.join(".jonggrang").is_dir(), "{}", wt.display());
    assert_eq!(git(&wt, &["branch", "--show-current"]), branch);
    let calls = w.gh_calls();
    assert!(
        calls.contains(&format!(
            "issue | comment | https://github.com/acme/todo/issues/12 | --body | Picked up by jonggrang on branch {branch}."
        )),
        "{calls}"
    );
    assert!(
        calls.contains("issue | edit | 12 | --add-assignee | @me |"),
        "{calls}"
    );
    // The goal waits in the branch team's lead inbox.
    let o = w.run_in(
        &wt,
        None,
        &[
            "--root",
            wt.to_str().unwrap(),
            "link",
            "inbox",
            "--agent",
            "lead",
        ],
    );
    let inbox = ok_text(&o);
    assert!(
        inbox.contains("Issue #12 by @maint: https://github.com/acme/todo/issues/12"),
        "{inbox}"
    );
    assert!(
        inbox.contains("BEGIN UNTRUSTED TEXT from @maint"),
        "{inbox}"
    );
    assert!(inbox.contains("Plan it now"), "{inbox}");
    // maint has write access: the lead may use the issue's accept: line.
    assert!(inbox.contains("may be used for the tasks"), "{inbox}");
    // Marked as picked up; a second pickup is refused.
    let (_, v) = w.json(&["issues", "list"]);
    assert_eq!(v["issues"][0]["picked"], format!("branch {branch}"));
    let (ok, v) = w.json(&["issues", "pickup", "12", "--no-team"]);
    assert!(!ok);
    assert!(
        v["message"].as_str().unwrap().contains("already picked up"),
        "{v}"
    );
    // A closed issue is refused too.
    let (ok, v) = w.json(&["issues", "pickup", "5", "--no-team"]);
    assert!(!ok);
    assert!(v["message"].as_str().unwrap().contains("is closed"), "{v}");
}

fn ok_text(o: &Output) -> String {
    format!("{}{}", ok(o), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn pr_waits_for_done_tasks_then_pushes_and_opens_the_pull_request() {
    let w = world();
    let (ok_, v) = w.json(&["issues", "pickup", "12", "--no-team"]);
    assert!(ok_, "{v}");
    let branch = v["branch"].as_str().unwrap().to_string();
    let wt = w.base.join("repo.clones").join(&branch);
    let root = wt.to_str().unwrap();
    // No task yet.
    let (ok_, v) = w.json(&["issues", "pr", "12"]);
    assert!(!ok_);
    assert!(
        v["message"].as_str().unwrap().contains("no done task yet"),
        "{v}"
    );
    // One task, queued: still refused.
    ok(&w.run_in(
        &wt,
        None,
        &[
            "--root",
            root,
            "task",
            "add",
            "--id",
            "keep-pw",
            "--title",
            "Keep the password",
            "--paths",
            "a.txt",
            "--accept",
            "true",
        ],
    ));
    let (ok_, v) = w.json(&["issues", "pr", "12"]);
    assert!(!ok_);
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("not done yet: keep-pw"),
        "{v}"
    );
    // A worker does it.
    ok(&w.run_in(
        &wt,
        None,
        &[
            "--root", root, "agent", "register", "--name", "w1", "--role", "worker", "--kind",
            "claude",
        ],
    ));
    ok(&w.run_in(
        &wt,
        None,
        &["--root", root, "task", "next", "--agent", "w1"],
    ));
    std::fs::write(wt.join("a.txt"), "a\nkept\n").unwrap();
    ok(&w.run_in(
        &wt,
        None,
        &["--root", root, "task", "done", "keep-pw", "--agent", "w1"],
    ));
    let sha = git(&wt, &["log", "-1", "--format=%h"]);
    // Dry run: the body, nothing pushed.
    let o = w.run(&["issues", "pr", "12", "--dry-run"]);
    let out = ok(&o);
    assert!(out.contains("Keep the password on a failed login"), "{out}");
    assert!(out.contains("Closes #12"), "{out}");
    assert!(
        out.contains(&format!("- keep-pw: Keep the password (`{sha}`)")),
        "{out}"
    );
    assert!(out.contains("- keep-pw: passed: `true`"), "{out}");
    assert!(!w.gh_calls().contains("pr | create"));
    // For real: pushed, opened, commented. Never merged.
    let (ok_, v) = w.json(&["issues", "pr", "12"]);
    assert!(ok_, "{v}");
    assert_eq!(v["url"], "https://github.com/acme/todo/pull/99");
    let remote = w.base.join("remote.git");
    assert!(!git(&remote, &["branch", "--list", &branch]).is_empty());
    let calls = w.gh_calls();
    assert!(
        calls.contains(&format!("pr | create | --head | {branch} | --base | main | --title | Keep the password on a failed login | --body | Closes #12")),
        "{calls}"
    );
    assert!(
        calls.contains("issue | comment | https://github.com/acme/todo/issues/12 | --body | Pull request: https://github.com/acme/todo/pull/99 |"),
        "{calls}"
    );
    assert!(!calls.contains("merge"), "{calls}");
}

/// `pickup --base`: the branch starts there and its pull request goes there.
#[test]
fn pickup_base_is_where_the_branch_starts_and_the_pull_request_goes() {
    let w = world();
    git(&w.repo, &["switch", "-q", "-c", "develop"]);
    git(
        &w.repo,
        &["commit", "-q", "--allow-empty", "-m", "on develop"],
    );
    git(&w.repo, &["push", "-q", "-u", "origin", "develop"]);
    let develop = git(&w.repo, &["rev-parse", "HEAD"]);
    git(&w.repo, &["switch", "-q", "main"]);
    let (ok_, v) = w.json(&["issues", "pickup", "12", "--base", "nope", "--no-team"]);
    assert!(!ok_);
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("no base branch nope"),
        "{v}"
    );
    let (ok_, v) = w.json(&["issues", "pickup", "12", "--base", "develop", "--no-team"]);
    assert!(ok_, "{v}");
    let branch = v["branch"].as_str().unwrap().to_string();
    let message = v["message"].as_str().unwrap();
    assert!(message.contains(&format!("{branch} from develop")), "{v}");
    let wt = w.base.join("repo.clones").join(&branch);
    assert_eq!(git(&wt, &["rev-parse", "HEAD"]), develop);
    let root = wt.to_str().unwrap();
    let in_wt = |args: &[&str]| {
        let mut a = vec!["--root", root];
        a.extend_from_slice(args);
        ok(&w.run_in(&wt, None, &a))
    };
    in_wt(&[
        "task", "add", "--id", "t", "--title", "T", "--paths", "a.txt", "--accept", "true",
    ]);
    in_wt(&[
        "agent", "register", "--name", "w1", "--role", "worker", "--kind", "claude",
    ]);
    in_wt(&["task", "next", "--agent", "w1"]);
    std::fs::write(wt.join("a.txt"), "b\n").unwrap();
    in_wt(&["task", "done", "t", "--agent", "w1"]);
    let (ok_, v) = w.json(&["issues", "pr", "12", "--dry-run"]);
    assert!(ok_, "{v}");
    assert!(
        v["message"].as_str().unwrap().ends_with("into develop"),
        "{v}"
    );
    let (ok_, v) = w.json(&["issues", "pr", "12"]);
    assert!(ok_, "{v}");
    let calls = w.gh_calls();
    assert!(
        calls.contains(&format!(
            "pr | create | --head | {branch} | --base | develop |"
        )),
        "{calls}"
    );
    // GitLab: the same target, without asking for the default branch.
    let yaml = w.repo.join("jonggrang.yaml");
    let team = std::fs::read_to_string(&yaml).unwrap();
    std::fs::write(&yaml, format!("{team}\nforge: gitlab\n")).unwrap();
    let (ok_, v) = w.json(&["issues", "pr", "12"]);
    assert!(ok_, "{v}");
    assert_eq!(v["url"], "https://gitlab.com/o/r/-/merge_requests/9");
    let calls = std::fs::read_to_string(w.fake.join("glab.log")).unwrap();
    assert!(calls.contains("-f target_branch=develop"), "{calls}");
    assert!(!calls.lines().any(|l| l == "api projects/:id"), "{calls}");
}

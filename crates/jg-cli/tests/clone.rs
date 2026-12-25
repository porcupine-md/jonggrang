//! `jonggrang branch` (old name: `clone`): worktree beside the repo on the
//! user's branch, verbatim (folder: its slug), from the latest main,
//! `branch list`, `branch close` (push or confirmed drop, the branch's
//! workspace closed through a fake candi socket, branch kept).
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

mod common;

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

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

fn commit(dir: &Path, file: &str, text: &str) -> String {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", text]);
    git(dir, &["rev-parse", "HEAD"])
}

struct World {
    _t: tempfile::TempDir,
    base: PathBuf,
    home: PathBuf,
    repo: PathBuf,
    remote: PathBuf,
}

/// `repo` (main pushed to the bare `remote.git`), then a newer commit pushed
/// to the remote from another checkout: the local main is one behind.
fn world() -> (World, String) {
    // Short: FakeSession binds a socket under `home`.
    let t = common::short_tempdir();
    let base = t.path().canonicalize().unwrap();
    let home = base.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let remote = base.join("remote.git");
    git(&base, &["init", "-q", "--bare", remote.to_str().unwrap()]);
    let repo = base.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    commit(&repo, "a.txt", "first");
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    let other = base.join("other");
    git(
        &base,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    let newer = commit(&other, "b.txt", "newer on origin");
    git(&other, &["push", "-q", "origin", "main"]);
    (
        World {
            _t: t,
            base,
            home,
            repo,
            remote,
        },
        newer,
    )
}

fn jg(w: &World, cwd: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(cwd)
        .env("HOME", &w.home)
        .env("XDG_CONFIG_HOME", w.home.join(".config"))
        .env("NO_COLOR", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .env_remove("JG_ROOT")
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .stdin(Stdio::null())
        .output()
        .expect("spawn jonggrang")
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

fn err(o: &Output) -> String {
    assert!(
        !o.status.success(),
        "should fail: {}",
        String::from_utf8_lossy(&o.stdout)
    );
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// A candi session that answers every request with an empty result and
/// records the methods.
struct FakeSession {
    requests: Arc<Mutex<Vec<Value>>>,
}

impl FakeSession {
    fn start(w: &World, session: &str) -> FakeSession {
        let dir = w.home.join(".config/candi/sessions").join(session);
        std::fs::create_dir_all(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("candi.sock")).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                log.lock().unwrap().push(req.clone());
                let mut s = stream;
                let _ = writeln!(s, "{}", json!({"id": req["id"], "result": {}}));
            }
        });
        FakeSession { requests }
    }

    fn called(&self, m: &str) -> bool {
        self.calls(m) > 0
    }

    fn calls(&self, m: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["method"] == m)
            .count()
    }

    fn all(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
}

fn list(w: &World) -> Vec<Value> {
    let out = ok(&jg(w, &w.repo, &["--json", "branch", "list"]));
    serde_json::from_str::<Value>(&out)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn clone_starts_from_the_latest_origin_main_beside_the_repo() {
    let (w, newer) = world();
    let out = ok(&jg(
        &w,
        &w.repo,
        &["--json", "branch", "feat/foo", "--no-team"],
    ));
    let v: Value = serde_json::from_str(&out).unwrap();
    let path = w.base.join("repo.clones/feat-foo");
    assert_eq!(v["path"], json!(path));
    assert_eq!(v["branch"], "feat/foo");
    assert_eq!(v["name"], "feat-foo");
    // No team yet: no session, no workspace (never a session of its own).
    assert!(v["session"].is_null() && v["workspace"].is_null(), "{v}");
    // Fetched: the clone is on origin's newer main, not the stale local one.
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), newer);
    assert_eq!(git(&path, &["branch", "--show-current"]), "feat/foo");
    // Its own fresh ledger; nothing was set up in the repo itself.
    assert!(path.join(".jonggrang/state.db").is_file());
    assert!(!w.repo.join(".jonggrang").exists());
    // The repo's own checkout did not move.
    assert_eq!(git(&w.repo, &["branch", "--show-current"]), "main");

    let e = err(&jg(&w, &w.repo, &["branch", "feat/foo", "--no-team"]));
    assert!(e.contains("already checked out"), "{e}");
    let e = err(&jg(&w, &w.repo, &["branch", "bad..name", "--no-team"]));
    assert!(e.contains("not a valid git branch name"), "{e}");
}

/// The team part is `up` run in the clone (same team config resolution):
/// `--dry-run` prints the team `up` would start there.
#[test]
fn clone_runs_up_in_the_clone() {
    let (w, _) = world();
    std::fs::write(
        w.repo.join("jonggrang.yaml"),
        "tabs:\n  - name: core\n    board: right\nagents:\n  - {name: chief, role: lead, harness: claude, tab: core}\n",
    )
    .unwrap();
    git(&w.repo, &["add", "jonggrang.yaml"]);
    git(&w.repo, &["commit", "-q", "-m", "team"]);
    git(&w.repo, &["pull", "-q", "--rebase", "origin", "main"]);
    git(&w.repo, &["push", "-q", "origin", "main"]);
    let o = jg(&w, &w.repo, &["branch", "bar", "--dry-run", "--no-files"]);
    let out = ok(&o);
    assert!(out.contains("chief"), "{out}");
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(e.contains("repo.clones/bar/jonggrang.yaml"), "{e}");
}

#[test]
fn clone_list_and_close_without_push() {
    let (w, _) = world();
    ok(&jg(&w, &w.repo, &["branch", "foo", "--no-team"]));
    let path = w.base.join("repo.clones/foo");
    let l = list(&w);
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0]["name"], "foo");
    assert_eq!(l[0]["alive"], false);

    // Its team runs as workspace w3 in the parent's session `main-s`.
    let fake = FakeSession::start(&w, "main-s");
    std::fs::write(
        path.join(".jonggrang/runtime.json"),
        json!({"session": "main-s", "workspace": "w3", "branch": "foo"}).to_string(),
    )
    .unwrap();
    let l = list(&w);
    assert_eq!(l[0]["alive"], true);
    assert_eq!(
        (&l[0]["session"], &l[0]["workspace"]),
        (&json!("main-s"), &json!("w3"))
    );

    std::fs::write(path.join("wip.txt"), "unsaved").unwrap();
    // No terminal: a choice is required, then a confirmation.
    let e = err(&jg(&w, &w.repo, &["branch", "close", "foo"]));
    assert!(e.contains("--push") && e.contains("--no-push --yes"), "{e}");
    let e = err(&jg(&w, &w.repo, &["branch", "close", "foo", "--no-push"]));
    assert!(
        e.contains("will be deleted") && e.contains("wip.txt"),
        "{e}"
    );
    // init's own files in the clone are not the user's changes.
    assert!(
        !e.contains("jonggrang.yaml") && !e.contains(".gitignore"),
        "{e}"
    );
    assert!(e.contains("--yes"), "{e}");
    assert!(path.exists() && !fake.called("workspace.close"));

    let o = jg(
        &w,
        &w.repo,
        &["branch", "close", "foo", "--no-push", "--yes"],
    );
    ok(&o);
    assert!(!path.exists());
    assert!(
        !w.base.join("repo.clones").exists(),
        "empty clones dir removed"
    );
    // Only the clone's workspace is closed; the shared session keeps running.
    assert_eq!(fake.calls("workspace.close"), 1);
    assert!(!fake.called("server.stop"));
    for r in fake.all() {
        if r["method"] == "workspace.close" {
            assert_eq!(r["params"]["workspace_id"], "w3");
        }
    }
    // The branch stays; nothing was pushed.
    git(&w.repo, &["rev-parse", "--verify", "refs/heads/foo"]);
    let remote_heads = git(&w.remote, &["for-each-ref", "--format=%(refname)"]);
    assert!(!remote_heads.contains("heads/foo"), "{remote_heads}");
    assert!(list(&w).is_empty());
}

#[test]
fn clone_close_from_inside_pushes_the_branch() {
    let (w, _) = world();
    ok(&jg(&w, &w.repo, &["branch", "feat/bar", "--no-team"]));
    let path = w.base.join("repo.clones/feat-bar");
    let sha = commit(&path, "c.txt", "work in the clone");
    // No name: the clone the cwd is in. The real branch name is pushed.
    ok(&jg(&w, &path, &["branch", "close", "--push"]));
    assert_eq!(git(&w.remote, &["rev-parse", "refs/heads/feat/bar"]), sha);
    assert!(!path.exists());
    git(&w.repo, &["rev-parse", "--verify", "refs/heads/feat/bar"]);

    let e = err(&jg(&w, &w.repo, &["branch", "close", "--push"]));
    assert!(e.contains("not inside a branch worktree"), "{e}");
}

/// `clone` is the old name of `branch` and still works (old scripts, old
/// candi clients), as is `clone list` / `clone close`.
#[test]
fn clone_is_a_hidden_alias_of_branch() {
    let (w, _) = world();
    let out = ok(&jg(
        &w,
        &w.repo,
        &["--json", "clone", "old/name", "--no-team"],
    ));
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["branch"], "old/name");
    let out = ok(&jg(&w, &w.repo, &["--json", "clone", "list"]));
    assert!(out.contains("old/name"), "{out}");
    ok(&jg(
        &w,
        &w.repo,
        &["clone", "close", "old/name", "--no-push", "--yes"],
    ));
    assert!(list(&w).is_empty());
    // Help names `branch`; `clone` stays hidden.
    let help = ok(&jg(&w, &w.repo, &["--help"]));
    assert!(help.contains("branch"), "{help}");
    assert!(
        !help.lines().any(|l| l.trim_start().starts_with("clone")),
        "{help}"
    );
}

#[test]
fn without_a_remote_the_clone_starts_from_local_main_with_a_generated_name() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    let home = base.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = base.join("solo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    let head = commit(&repo, "a.txt", "only");
    git(&repo, &["checkout", "-q", "-b", "side"]);
    commit(&repo, "s.txt", "side work");
    let w = World {
        _t: t,
        base: base.clone(),
        home,
        repo: repo.clone(),
        remote: base.join("none"),
    };
    let out = ok(&jg(&w, &repo, &["--json", "branch", "--no-team"]));
    let v: Value = serde_json::from_str(&out).unwrap();
    let name = v["name"].as_str().unwrap();
    assert!(
        name.contains('-') && name.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
        "{name}"
    );
    let path = base.join("solo.clones").join(name);
    assert_eq!(
        git(&path, &["rev-parse", "HEAD"]),
        head,
        "from main, not the checked-out side branch"
    );
}

/// A repo without jonggrang.yaml and a global team file: the branch gets no
/// generated jonggrang.yaml and its team uses the global file, so `up` has
/// nothing to ask ("Two team configs ... Use which?").
#[test]
fn branch_without_a_project_team_file_uses_the_global_one() {
    let (w, _) = world();
    let g = w.home.join(".config/jonggrang");
    std::fs::create_dir_all(&g).unwrap();
    std::fs::write(
        g.join("jonggrang.yaml"),
        "tabs:\n  - name: core\n    board: right\nagents:\n  - {name: boss, role: lead, harness: claude, tab: core}\n",
    )
    .unwrap();
    let o = jg(&w, &w.repo, &["branch", "baz", "--dry-run", "--no-files"]);
    let out = ok(&o);
    assert!(out.contains("boss"), "{out}");
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(e.contains("team config: global"), "{e}");
    assert!(!e.contains("Two team configs"), "{e}");
    assert!(!w.base.join("repo.clones/baz/jonggrang.yaml").exists());
}

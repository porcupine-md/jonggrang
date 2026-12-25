//! Git view tests: hunk / line staging against real temp repositories
//! (modified, CRLF, no newline at EOF, new, deleted, renamed, binary,
//! untracked), commits, branches, stash, push/pull against a local bare
//! remote, and snapshots of the view.
use crate::app::{App, Mode, Opts};
use crate::draw::draw;
use crate::gitdata::Section;
use crate::gitview::{Modal, Panel, PreviewKind, Row};
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn git_out(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Ada")
        .env("GIT_AUTHOR_EMAIL", "ada@example.com")
        .env("GIT_COMMITTER_NAME", "Ada")
        .env("GIT_COMMITTER_EMAIL", "ada@example.com")
        .env("GIT_AUTHOR_DATE", "2026-01-02T03:04:05Z")
        .env("GIT_COMMITTER_DATE", "2026-01-02T03:04:05Z")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn git(dir: &Path, args: &[&str]) {
    git_out(dir, args);
}

/// A fresh repository `name` with local identity and config.
fn repo(t: &Path, name: &str) -> PathBuf {
    let r = t.join(name);
    std::fs::create_dir_all(&r).unwrap();
    git(&r, &["init", "-q", "-b", "main"]);
    for (k, v) in [
        ("user.name", "Ada"),
        ("user.email", "ada@example.com"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
        ("pull.rebase", "false"),
    ] {
        git(&r, &["config", k, v]);
    }
    r
}

const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n16\n17\n18\n19\n20\n";

fn open(r: &Path) -> App {
    let mut agents = HashMap::new();
    agents.insert("t2".to_string(), "claude-2".to_string());
    let mut a = App::new(Opts {
        root: r.to_path_buf(),
        target: None,
        diffs: false,
        git: true,
        cwd: r.to_path_buf(),
        agents,
        review: None,
        changes: false,
        task: None,
        select_file: None,
        issues: false,
        jonggrang: None,
    });
    a.prepare(160, 44);
    a
}

fn key(a: &mut App, c: KeyCode) {
    a.on_key(KeyEvent::new(c, KeyModifiers::NONE));
    a.prepare(160, 44);
}

fn ctrl(a: &mut App, c: char) {
    a.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn typ(a: &mut App, s: &str) {
    for c in s.chars() {
        key(a, KeyCode::Char(c));
    }
}

/// Wait for the background job, then let the app take its result.
fn wait(a: &mut App) {
    let t = Instant::now();
    while a.git.job.is_some() {
        assert!(t.elapsed() < Duration::from_secs(30), "job hangs");
        std::thread::sleep(Duration::from_millis(20));
        a.poll();
    }
    a.prepare(160, 44);
}

/// Select the files-panel row of `path` in `section` and open its diff.
fn select(a: &mut App, section: Section, path: &str) {
    a.focus_panel(Panel::Files);
    let i = a
        .git
        .rows
        .iter()
        .position(|r| r.section() == section && a.git.entry(r).is_some_and(|e| e.path == path))
        .unwrap_or_else(|| panic!("no row {section:?} {path}: {:?}", a.git.rows));
    a.git.fsel = i;
    a.git_preview();
    a.prepare(160, 44);
}

fn hunks(a: &App) -> usize {
    match &a.git.preview.kind {
        PreviewKind::Diff(h) => h.fd.hunks.len(),
        _ => panic!("no diff preview"),
    }
}

fn whole(a: &App) -> Option<&'static str> {
    match &a.git.preview.kind {
        PreviewKind::Diff(h) => h.whole,
        _ => panic!("no diff preview"),
    }
}

fn cached(r: &Path) -> String {
    git_out(r, &["diff", "--cached"])
}

fn unstaged(r: &Path) -> String {
    git_out(r, &["diff"])
}

/// A committed 20-line file, then lines 2 and 19 changed (two hunks).
fn two_hunks(t: &Path) -> PathBuf {
    let r = repo(t, "two");
    std::fs::write(r.join("f.txt"), TEN).unwrap();
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "init"]);
    std::fs::write(
        r.join("f.txt"),
        TEN.replace("2\n3\n", "two\n3\n")
            .replace("19\n", "nineteen\nextra\n"),
    )
    .unwrap();
    r
}

#[test]
fn stage_and_unstage_one_hunk() {
    let t = tempfile::tempdir().unwrap();
    let r = two_hunks(t.path());
    let mut a = open(&r);
    select(&mut a, Section::Changes, "f.txt");
    assert_eq!(hunks(&a), 2);
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.git.panel, Panel::Preview);
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char(' '));
    let c = cached(&r);
    assert!(
        c.contains("+nineteen") && c.contains("+extra") && !c.contains("+two"),
        "{c}"
    );
    let u = unstaged(&r);
    assert!(u.contains("+two") && !u.contains("nineteen"), "{u}");
    // The preview stays on the file's unstaged diff, now one hunk.
    assert_eq!(hunks(&a), 1);
    assert_eq!(a.git.panel, Panel::Preview);
    // Unstage it again from the staged diff.
    select(&mut a, Section::Staged, "f.txt");
    assert_eq!(hunks(&a), 1);
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Char(' '));
    assert_eq!(cached(&r), "");
    assert!(unstaged(&r).contains("+nineteen"));
}

#[test]
fn stage_single_lines() {
    let t = tempfile::tempdir().unwrap();
    let r = two_hunks(t.path());
    let mut a = open(&r);
    select(&mut a, Section::Changes, "f.txt");
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Char('j'));
    // Line mode on hunk 2: `-19`, `+nineteen`, `+extra`; stage `+extra`.
    key(&mut a, KeyCode::Enter);
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char(' '));
    let c = cached(&r);
    assert!(
        c.contains("+extra") && !c.contains("nineteen") && !c.contains("-19"),
        "{c}"
    );
    // Index now holds 19 and extra; the worktree still differs on 19.
    let idx = git_out(&r, &["show", ":f.txt"]);
    assert!(idx.contains("19\nextra\n20\n"), "{idx}");
    // Line mode stays on; unstage that line from the staged side.
    select(&mut a, Section::Staged, "f.txt");
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Enter);
    key(&mut a, KeyCode::Char(' '));
    assert_eq!(cached(&r), "");
    // Range: v then j picks two lines; stage `-19` + `+nineteen`.
    select(&mut a, Section::Changes, "f.txt");
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Char('G'));
    key(&mut a, KeyCode::Char('v'));
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char(' '));
    let idx = git_out(&r, &["show", ":f.txt"]);
    assert!(idx.contains("18\nnineteen\n20\n"), "{idx}");
}

#[test]
fn discard_hunk_asks_first() {
    let t = tempfile::tempdir().unwrap();
    let r = two_hunks(t.path());
    let mut a = open(&r);
    select(&mut a, Section::Changes, "f.txt");
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Char('d'));
    assert!(
        matches!(&a.git.modal, Some(Modal::Confirm { title, .. }) if title.contains("discard hunk 1 of f.txt"))
    );
    key(&mut a, KeyCode::Char('n'));
    assert!(std::fs::read_to_string(r.join("f.txt"))
        .unwrap()
        .contains("two"));
    key(&mut a, KeyCode::Char('d'));
    key(&mut a, KeyCode::Char('y'));
    let w = std::fs::read_to_string(r.join("f.txt")).unwrap();
    assert!(w.contains("1\n2\n3\n") && w.contains("nineteen"), "{w}");
}

#[test]
fn crlf_and_missing_final_newline() {
    let t = tempfile::tempdir().unwrap();
    let r = repo(t.path(), "crlf");
    std::fs::write(r.join("w.txt"), "a\r\nb\r\nc\r\n").unwrap();
    std::fs::write(r.join("n.txt"), "x\ny\nz").unwrap();
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "init"]);
    std::fs::write(r.join("w.txt"), "a\r\nB\r\nc\r\n").unwrap();
    std::fs::write(r.join("n.txt"), "x\ny\nZ").unwrap();
    let mut a = open(&r);
    for f in ["w.txt", "n.txt"] {
        select(&mut a, Section::Changes, f);
        assert_eq!(whole(&a), None);
        a.git.panel = Panel::Preview;
        key(&mut a, KeyCode::Char(' '));
    }
    assert_eq!(git_out(&r, &["show", ":w.txt"]), "a\r\nB\r\nc\r\n");
    assert_eq!(git_out(&r, &["show", ":n.txt"]), "x\ny\nZ");
    assert_eq!(unstaged(&r), "");
    // And back.
    for f in ["n.txt", "w.txt"] {
        select(&mut a, Section::Staged, f);
        a.git.panel = Panel::Preview;
        key(&mut a, KeyCode::Char(' '));
    }
    assert_eq!(cached(&r), "");
    // Adding a final newline is a hunk too.
    std::fs::write(r.join("n.txt"), "x\ny\nz\n").unwrap();
    a.git_refresh(true);
    select(&mut a, Section::Changes, "n.txt");
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Char(' '));
    assert_eq!(git_out(&r, &["show", ":n.txt"]), "x\ny\nz\n");
}

#[test]
fn whole_file_cases() {
    let t = tempfile::tempdir().unwrap();
    let r = repo(t.path(), "whole");
    std::fs::write(r.join("gone.txt"), "bye\n").unwrap();
    std::fs::write(r.join("old.txt"), TEN).unwrap();
    std::fs::write(r.join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "init"]);
    std::fs::remove_file(r.join("gone.txt")).unwrap();
    git(&r, &["mv", "old.txt", "new.txt"]);
    std::fs::write(r.join("bin.dat"), [0u8, 9, 9]).unwrap();
    std::fs::write(r.join("fresh.txt"), "hello\n").unwrap();
    let mut a = open(&r);
    // Deleted: whole file; Space in the preview stages the deletion.
    select(&mut a, Section::Changes, "gone.txt");
    assert_eq!(whole(&a), Some("deleted file"));
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Char(' '));
    assert!(cached(&r).contains("deleted file mode"));
    // Renamed (staged): whole file; unstaging restores both paths' index.
    select(&mut a, Section::Staged, "new.txt");
    assert_eq!(whole(&a), Some("renamed file"));
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Char(' '));
    let st = git_out(&r, &["status", "--porcelain"]);
    assert!(
        st.contains(" D old.txt") && st.contains("?? new.txt"),
        "{st}"
    );
    // Binary: whole file.
    select(&mut a, Section::Changes, "bin.dat");
    assert_eq!(whole(&a), Some("binary file"));
    key(&mut a, KeyCode::Char(' '));
    assert!(git_out(&r, &["diff", "--cached", "--stat"]).contains("bin.dat"));
    // Untracked: whole file, then staged it is a new file.
    select(&mut a, Section::Untracked, "fresh.txt");
    assert_eq!(whole(&a), Some("untracked file"));
    a.git.panel = Panel::Preview;
    key(&mut a, KeyCode::Char(' '));
    select(&mut a, Section::Staged, "fresh.txt");
    assert_eq!(whole(&a), Some("new file"));
    // `d` on an untracked file asks, then deletes.
    std::fs::write(r.join("junk.txt"), "x").unwrap();
    a.git_refresh(true);
    select(&mut a, Section::Untracked, "junk.txt");
    key(&mut a, KeyCode::Char('d'));
    assert!(
        matches!(&a.git.modal, Some(Modal::Confirm { title, .. }) if title.contains("junk.txt"))
    );
    key(&mut a, KeyCode::Char('y'));
    assert!(!r.join("junk.txt").exists());
    // `i` ignores, after a confirm.
    std::fs::write(r.join("log.out"), "x").unwrap();
    a.git_refresh(true);
    select(&mut a, Section::Untracked, "log.out");
    key(&mut a, KeyCode::Char('i'));
    key(&mut a, KeyCode::Enter);
    assert_eq!(
        std::fs::read_to_string(r.join(".gitignore")).unwrap(),
        "/log.out\n"
    );
    // `a` stages all, again unstages all.
    key(&mut a, KeyCode::Char('a'));
    assert_eq!(
        git_out(&r, &["status", "--porcelain"])
            .lines()
            .filter(|l| l.starts_with(' ') || l.starts_with('?'))
            .count(),
        0
    );
    key(&mut a, KeyCode::Char('a'));
    assert_eq!(cached(&r), "");
}

#[test]
fn first_commit_and_unstage_without_head() {
    let t = tempfile::tempdir().unwrap();
    let r = repo(t.path(), "empty");
    std::fs::write(r.join("a.txt"), "a\n").unwrap();
    let mut a = open(&r);
    assert!(a.git.log.is_empty());
    key(&mut a, KeyCode::Char('a'));
    assert!(cached(&r).contains("+a"));
    key(&mut a, KeyCode::Char('a'));
    assert_eq!(cached(&r), "");
    key(&mut a, KeyCode::Char('a'));
    key(&mut a, KeyCode::Char('c'));
    typ(&mut a, "feat: first");
    ctrl(&mut a, 's');
    wait(&mut a);
    assert_eq!(
        git_out(&r, &["log", "--format=%an <%ae> %s"]).trim(),
        "Ada <ada@example.com> feat: first"
    );
}

#[test]
fn commit_editor_enter_history_amend() {
    let t = tempfile::tempdir().unwrap();
    let r = two_hunks(t.path());
    let mut a = open(&r);
    // Nothing staged: c says so.
    key(&mut a, KeyCode::Char('c'));
    assert!(a.git.modal.is_none());
    assert!(a.flash.as_deref().unwrap().contains("nothing staged"));
    key(&mut a, KeyCode::Char('a'));
    key(&mut a, KeyCode::Char('c'));
    // ↑ in the empty editor recalls the last subject.
    key(&mut a, KeyCode::Up);
    match &a.git.modal {
        Some(Modal::Commit(ed)) => assert_eq!(ed.text(), "init"),
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::Down);
    typ(&mut a, "fix: numbers");
    ctrl(&mut a, 'j');
    a.on_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));
    typ(&mut a, "Body line.");
    key(&mut a, KeyCode::Enter);
    // Enter on the new empty line commits.
    key(&mut a, KeyCode::Enter);
    wait(&mut a);
    assert_eq!(
        git_out(&r, &["log", "-1", "--format=%B"]),
        "fix: numbers\n\nBody line.\n\n"
    );
    assert!(a
        .flash
        .as_deref()
        .unwrap()
        .contains("committed: fix: numbers"));
    // Amend: prefilled; change the subject.
    key(&mut a, KeyCode::Char('A'));
    match &a.git.modal {
        Some(Modal::Commit(ed)) => assert!(ed.amend && ed.text().starts_with("fix: numbers")),
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::End);
    typ(&mut a, "!");
    ctrl(&mut a, 's');
    wait(&mut a);
    assert_eq!(
        git_out(&r, &["log", "--format=%s"]),
        "fix: numbers!\ninit\n"
    );
    // Esc cancels.
    std::fs::write(r.join("f.txt"), "x\n").unwrap();
    a.git_refresh(true);
    key(&mut a, KeyCode::Char('a'));
    key(&mut a, KeyCode::Char('c'));
    typ(&mut a, "nope");
    key(&mut a, KeyCode::Esc);
    assert!(a.git.modal.is_none());
    assert_eq!(git_out(&r, &["log", "--format=%s"]).lines().count(), 2);
}

#[test]
fn branches_and_stash() {
    let t = tempfile::tempdir().unwrap();
    let r = two_hunks(t.path());
    let mut a = open(&r);
    // Stash with a message, then pop.
    key(&mut a, KeyCode::Char('s'));
    typ(&mut a, "wip numbers");
    key(&mut a, KeyCode::Enter);
    assert_eq!(unstaged(&r), "");
    assert_eq!(a.git.stashes.len(), 1);
    assert!(a.git.stashes[0].subject.contains("wip numbers"));
    a.focus_panel(Panel::Stash);
    key(&mut a, KeyCode::Char('g'));
    assert!(a.git.stashes.is_empty());
    assert!(unstaged(&r).contains("+two"));
    // New branch, commit on it, back to main, delete (unmerged → -D offer).
    a.focus_panel(Panel::Branches);
    key(&mut a, KeyCode::Char('n'));
    typ(&mut a, "feat");
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.git.status.head.branch.as_deref(), Some("feat"));
    git(&r, &["commit", "-qam", "feat work"]);
    a.git_refresh(true);
    let main = a
        .git
        .branches
        .iter()
        .position(|b| b.name == "main")
        .unwrap();
    a.git.bsel = main;
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.git.status.head.branch.as_deref(), Some("main"));
    // Rename feat → feature.
    a.git.bsel = a
        .git
        .branches
        .iter()
        .position(|b| b.name == "feat")
        .unwrap();
    key(&mut a, KeyCode::Char('R'));
    typ(&mut a, "ure");
    key(&mut a, KeyCode::Enter);
    assert!(a.git.branches.iter().any(|b| b.name == "feature"));
    a.git.bsel = a
        .git
        .branches
        .iter()
        .position(|b| b.name == "feature")
        .unwrap();
    key(&mut a, KeyCode::Char('D'));
    key(&mut a, KeyCode::Char('y'));
    match &a.git.modal {
        Some(Modal::Confirm { title, .. }) => assert!(title.contains("unmerged"), "{title}"),
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::Esc);
    assert!(a.git.branches.iter().any(|b| b.name == "feature"));
    // Merge it instead.
    key(&mut a, KeyCode::Char('M'));
    key(&mut a, KeyCode::Char('y'));
    assert_eq!(
        git_out(&r, &["log", "-1", "--format=%s"]).trim(),
        "feat work"
    );
    key(&mut a, KeyCode::Char('D'));
    key(&mut a, KeyCode::Char('y'));
    assert!(!a.git.branches.iter().any(|b| b.name == "feature"));
}

#[test]
fn conflicts_resolve_with_theirs() {
    let t = tempfile::tempdir().unwrap();
    let r = repo(t.path(), "conf");
    std::fs::write(r.join("c.txt"), "base\n").unwrap();
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "init"]);
    git(&r, &["switch", "-qc", "other"]);
    std::fs::write(r.join("c.txt"), "theirs\n").unwrap();
    git(&r, &["commit", "-qam", "theirs"]);
    git(&r, &["switch", "-q", "main"]);
    std::fs::write(r.join("c.txt"), "ours\n").unwrap();
    git(&r, &["commit", "-qam", "ours"]);
    let _ = Command::new("git")
        .arg("-C")
        .arg(&r)
        .args(["merge", "other"])
        .output();
    let mut a = open(&r);
    assert_eq!(a.git.status.head.state, Some("MERGING"));
    assert_eq!(a.git.status.conflicts.len(), 1);
    a.prepare(160, 44);
    select(&mut a, Section::Conflicts, "c.txt");
    key(&mut a, KeyCode::Char('t'));
    key(&mut a, KeyCode::Char('y'));
    assert_eq!(
        std::fs::read_to_string(r.join("c.txt")).unwrap(),
        "theirs\n"
    );
    assert!(a.git.status.conflicts.is_empty());
    // Commit the merge: the editor is prefilled with MERGE_MSG.
    key(&mut a, KeyCode::Char('c'));
    match &a.git.modal {
        Some(Modal::Commit(ed)) => assert!(
            ed.text().starts_with("Merge branch 'other'"),
            "{}",
            ed.text()
        ),
        m => panic!("{m:?}"),
    }
    ctrl(&mut a, 's');
    wait(&mut a);
    assert_eq!(a.git.status.head.state, None);
}

#[test]
fn push_pull_fetch_with_a_local_remote() {
    let t = tempfile::tempdir().unwrap();
    let bare = t.path().join("remote.git");
    git(
        t.path(),
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    let r = two_hunks(t.path());
    git(&r, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let mut a = open(&r);
    // First push: asks, sets the upstream.
    key(&mut a, KeyCode::Char('P'));
    match &a.git.modal {
        Some(Modal::Confirm { title, body, .. }) => {
            assert_eq!(title, "push main to origin?");
            assert!(body[0].contains("git push -u origin main"));
        }
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::Char('y'));
    assert!(a.git.job.is_some(), "push runs in the background");
    wait(&mut a);
    assert_eq!(a.git.status.head.upstream.as_deref(), Some("origin/main"));
    // Someone else pushes; we fetch, see ↓1, pull (fast-forward).
    let other = t.path().join("other");
    git(
        t.path(),
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    git(&other, &["config", "user.name", "Bob"]);
    git(&other, &["config", "user.email", "bob@example.com"]);
    std::fs::write(other.join("b.txt"), "b\n").unwrap();
    git(&other, &["add", "."]);
    git(&other, &["commit", "-qm", "bob: b"]);
    git(&other, &["push", "-q"]);
    key(&mut a, KeyCode::Char('f'));
    wait(&mut a);
    assert_eq!(a.git.status.head.behind, 1);
    key(&mut a, KeyCode::Char('p'));
    wait(&mut a);
    assert!(r.join("b.txt").exists());
    // Diverge: our commit vs theirs. Push is rejected → choice; pull
    // --ff-only fails → rebase.
    std::fs::write(other.join("b.txt"), "b2\n").unwrap();
    git(&other, &["commit", "-qam", "bob: b2"]);
    git(&other, &["push", "-q"]);
    key(&mut a, KeyCode::Char('a'));
    key(&mut a, KeyCode::Char('c'));
    typ(&mut a, "ours");
    ctrl(&mut a, 's');
    wait(&mut a);
    key(&mut a, KeyCode::Char('P'));
    wait(&mut a);
    match &a.git.modal {
        Some(Modal::Choice { title, options, .. }) => {
            assert_eq!(title, "push rejected");
            assert_eq!(options.iter().map(|o| o.0).collect::<String>(), "pf");
        }
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::Char('p'));
    wait(&mut a);
    match &a.git.modal {
        Some(Modal::Choice { title, .. }) => assert_eq!(title, "pull: cannot fast-forward"),
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::Char('r'));
    wait(&mut a);
    assert!(a.git.modal.is_none(), "{:?}", a.git.modal);
    assert_eq!((a.git.status.head.ahead, a.git.status.head.behind), (1, 0));
    key(&mut a, KeyCode::Char('P'));
    wait(&mut a);
    assert!(a.git.modal.is_none(), "{:?}", a.git.modal);
    assert_eq!(git_out(&bare, &["log", "-1", "--format=%s"]).trim(), "ours");
    // An unreachable remote fails with the error in a dismissable panel.
    git(
        &r,
        &[
            "remote",
            "set-url",
            "origin",
            "https://127.0.0.1:9/nope.git",
        ],
    );
    key(&mut a, KeyCode::Char('f'));
    wait(&mut a);
    assert!(matches!(
        &a.git.modal,
        Some(Modal::Message { error: true, .. })
    ));
    key(&mut a, KeyCode::Esc);
    assert!(a.git.modal.is_none());
}

/// Dirty work tree: rebase after a diverged pull offers autostash.
/// A conflicting re-apply is a note, not a failed rebase.
#[test]
fn pull_rebase_autostash_stashes_and_notes_conflicts() {
    let t = tempfile::tempdir().unwrap();
    let bare = t.path().join("remote.git");
    git(
        t.path(),
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    let r = repo(t.path(), "local");
    std::fs::write(r.join("f.txt"), "base\n").unwrap();
    std::fs::write(r.join("g.txt"), "g\n").unwrap();
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "init"]);
    git(&r, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&r, &["push", "-q", "-u", "origin", "main"]);
    let other = t.path().join("other");
    git(
        t.path(),
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    git(&other, &["config", "user.name", "Bob"]);
    git(&other, &["config", "user.email", "bob@example.com"]);

    // Local commit plus an unstaged edit that does not overlap the remote.
    std::fs::write(r.join("g.txt"), "g\nours\n").unwrap();
    git(&r, &["commit", "-qam", "ours"]);
    std::fs::write(r.join("f.txt"), "base\ndirty\n").unwrap();
    std::fs::write(other.join("other.txt"), "remote\n").unwrap();
    git(&other, &["add", "other.txt"]);
    git(&other, &["commit", "-qm", "theirs"]);
    git(&other, &["push", "-q"]);

    let mut a = open(&r);
    key(&mut a, KeyCode::Char('p'));
    wait(&mut a);
    match &a.git.modal {
        Some(Modal::Choice { title, .. }) => assert_eq!(title, "pull: cannot fast-forward"),
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::Char('r'));
    wait(&mut a);
    match &a.git.modal {
        Some(Modal::Confirm { title, body, .. }) => {
            assert_eq!(title, "stash local changes and rebase?");
            let text = body.join("\n");
            assert!(
                text.contains("stashes") && text.contains("re-applies"),
                "{text}"
            );
        }
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::Char('y'));
    wait(&mut a);
    assert!(a.git.modal.is_none(), "{:?}", a.git.modal);
    assert_eq!(
        std::fs::read_to_string(r.join("f.txt")).unwrap(),
        "base\ndirty\n"
    );
    assert!(r.join("other.txt").exists());
    assert_eq!((a.git.status.head.ahead, a.git.status.head.behind), (1, 0));

    // Same choice when the re-apply conflicts: note, rebase still landed.
    std::fs::write(r.join("f.txt"), "local-dirty\n").unwrap();
    std::fs::write(other.join("f.txt"), "remote-line\n").unwrap();
    git(&other, &["commit", "-qam", "theirs f"]);
    git(&other, &["push", "-q"]);
    key(&mut a, KeyCode::Char('p'));
    wait(&mut a);
    key(&mut a, KeyCode::Char('r'));
    wait(&mut a);
    match &a.git.modal {
        Some(Modal::Confirm { title, .. }) => {
            assert_eq!(title, "stash local changes and rebase?")
        }
        m => panic!("{m:?}"),
    }
    key(&mut a, KeyCode::Char('y'));
    wait(&mut a);
    match &a.git.modal {
        Some(Modal::Message {
            title, body, error, ..
        }) => {
            assert!(*error);
            assert_eq!(title, "stash re-apply conflicted");
            let text = body.join("\n");
            assert!(
                text.contains("stashed") && text.contains("re-applied") && text.contains("stash"),
                "{text}"
            );
        }
        m => panic!("{m:?}"),
    }
    assert!(
        !a.git.status.conflicts.is_empty(),
        "work tree should show the conflict"
    );
    assert!(git_out(&r, &["stash", "list"]).contains("autostash"));
}

// ───────────────────────── snapshots ─────────────────────────

fn render(a: &mut App, w: u16, h: u16) -> String {
    a.prepare(w, h);
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| draw(f, a)).unwrap();
    let buf = t.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        let mut line = String::new();
        for x in 0..w {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn snapshot(name: &str, got: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/snapshots")
        .join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        got, want,
        "snapshot {name} differs (UPDATE_SNAPSHOTS=1 to accept):\n{got}"
    );
}

/// `demo`: agent task commits (one with Co-authored-by), a merged
/// branch, a remote-tracking ref, a stash, and staged/unstaged/untracked
/// changes. Fixed dates, so commit ids are stable.
fn demo(t: &Path) -> PathBuf {
    let r = repo(t, "demo");
    std::fs::create_dir_all(r.join("todo")).unwrap();
    std::fs::write(r.join("README.md"), "# demo\n").unwrap();
    std::fs::write(r.join("todo/store.py"), TEN).unwrap();
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "chore: init"]);
    git(&r, &["switch", "-qc", "feat"]);
    std::fs::write(r.join("todo/fmt.py"), "def fmt(x):\n    return x\n").unwrap();
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "t2: Todo formatter"]);
    git(&r, &["switch", "-q", "main"]);
    std::fs::write(r.join("todo/cli.py"), "print('todo')\n").unwrap();
    git(&r, &["add", "."]);
    git(
        &r,
        &[
            "commit",
            "-qm",
            "t1: Todo store",
            "-m",
            "Co-authored-by: claude-1 <c1@jonggrang>",
        ],
    );
    git(&r, &["merge", "-q", "--no-ff", "--no-edit", "feat"]);
    git(&r, &["update-ref", "refs/remotes/origin/main", "HEAD~1"]);
    git(&r, &["tag", "v0.1", "HEAD~1"]);
    std::fs::write(r.join("README.md"), "# demo\nstashed\n").unwrap();
    git(&r, &["stash", "push", "-q", "-m", "readme tweak"]);
    std::fs::write(
        r.join("todo/store.py"),
        TEN.replace("2\n3\n", "two\n3\n")
            .replace("19\n", "nineteen\nextra\n"),
    )
    .unwrap();
    std::fs::write(r.join("todo/fmt.py"), "def fmt(x):\n    return str(x)\n").unwrap();
    git(&r, &["add", "todo/fmt.py"]);
    std::fs::write(r.join("notes.md"), "todo\n").unwrap();
    r
}

#[test]
fn snapshot_git_view() {
    let t = tempfile::tempdir().unwrap();
    let r = demo(t.path());
    let mut a = open(&r);
    assert_eq!(a.mode, Mode::Git);
    for (w, h) in [(80, 24), (160, 44)] {
        let out = render(&mut a, w, h);
        snapshot(&format!("git_{w}"), &out);
        assert!(out.lines().all(|l| l.chars().count() <= w as usize));
        assert!(out.contains(" 3 Git "), "{out}");
    }
    let out = render(&mut a, 160, 44);
    for want in [
        "1 Files  2 Uncommitted  3 Git  4 Changes",
        "Staged",
        "Changes",
        "Untracked",
        "notes.md",
        "HEAD→main",
        "origin/main",
        "tag v0.1",
        "⚙ t2 claude-2",
        "⚙ t1 claude-1",
        "readme tweak",
        "Space stage/unstage",
    ] {
        assert!(out.contains(want), "missing {want:?}:\n{out}");
    }
    // Rows: staged fmt.py, unstaged store.py.
    assert!(matches!(a.git.rows[0], Row::Header(Section::Staged, 1)));
}

#[test]
fn snapshot_hunk_selected_and_staged() {
    let t = tempfile::tempdir().unwrap();
    let r = demo(t.path());
    let mut a = open(&r);
    select(&mut a, Section::Changes, "todo/store.py");
    key(&mut a, KeyCode::Enter);
    key(&mut a, KeyCode::Char('j'));
    let out = render(&mut a, 160, 44);
    snapshot("git_hunk_160", &out);
    assert!(out.contains("hunk 2/2"), "{out}");
    assert!(
        out.lines()
            .any(|l| l.contains("▌") && l.contains("+ nineteen")),
        "{out}"
    );
    assert!(
        !out.lines().any(|l| l.contains("▌") && l.contains("+ two")),
        "{out}"
    );
    key(&mut a, KeyCode::Char(' '));
    let out = render(&mut a, 160, 44);
    snapshot("git_hunk_staged_160", &out);
    assert!(out.contains("staged hunk 2/2 of todo/store.py"), "{out}");
    // Line mode marks the cursor line.
    key(&mut a, KeyCode::Enter);
    let out = render(&mut a, 80, 24);
    snapshot("git_lines_80", &out);
    assert!(
        out.lines()
            .any(|l| l.contains('▶') && (l.contains("- 2") || l.contains("+ two"))),
        "{out}"
    );
}

#[test]
fn snapshot_commit_modal_and_log() {
    let t = tempfile::tempdir().unwrap();
    let r = demo(t.path());
    let mut a = open(&r);
    key(&mut a, KeyCode::Char('c'));
    typ(&mut a, "feat: format todos");
    let out = render(&mut a, 80, 24);
    snapshot("git_commit_80", &out);
    assert!(
        out.contains(" commit ") && out.contains("feat: format todos"),
        "{out}"
    );
    assert!(out.contains("Ctrl+S commit"), "{out}");
    key(&mut a, KeyCode::Esc);
    a.focus_panel(Panel::Log);
    let out = render(&mut a, 160, 44);
    snapshot("git_log_160", &out);
    assert!(out.contains("Merge branch 'feat'"), "{out}");
    assert!(out.contains("●"), "{out}");
    key(&mut a, KeyCode::Char('?'));
    let out = render(&mut a, 80, 24);
    assert!(out.contains("git · help"), "{out}");
}

#[test]
fn not_a_repository() {
    let t = tempfile::tempdir().unwrap();
    let mut a = open(t.path());
    let out = render(&mut a, 80, 24);
    assert!(out.contains("not a git repository"), "{out}");
    key(&mut a, KeyCode::Char('1'));
    assert_eq!(a.mode, Mode::Files);
}

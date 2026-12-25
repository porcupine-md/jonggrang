//! The Changes view: recent jonggrang task commits, newest first, with
//! "Uncommitted" pinned on top while the tree is dirty; the selected
//! entry's diff shows in the shared diff renderer ([`crate::diffview`]).
//!
//! Everything comes from git: a task commit is one with a
//! `Jonggrang-Task:` trailer (or a `tN: title` subject). The view follows
//! new commits by polling `HEAD` on the viewer's refresh tick.
use crate::gitdata::{read, read_or_empty, task_of};
use std::path::Path;

/// How many commits `git log` reads.
pub const LOG_LIMIT: usize = 300;
/// Untracked files over this size are left out of the Uncommitted diff.
const UNTRACKED_MAX: u64 = 256 * 1024;
/// At most this many untracked files are shown in it.
const UNTRACKED_FILES: usize = 100;

/// One task commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskCommit {
    pub sha: String,
    pub short: String,
    pub task: String,
    /// The subject without its `<task>: ` prefix.
    pub title: String,
    pub agent: Option<String>,
    /// Commit time (unix seconds).
    pub time: i64,
    pub added: usize,
    pub removed: usize,
    pub files: usize,
}

/// A row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// The working tree against HEAD (only while dirty).
    Uncommitted,
    Commit(TaskCommit),
}

impl Entry {
    /// A stable key: `""` for Uncommitted, else the commit sha.
    pub fn key(&self) -> &str {
        match self {
            Entry::Uncommitted => "",
            Entry::Commit(c) => &c.sha,
        }
    }
}

/// The `--format` [`parse_log`] reads, followed by `--numstat` lines.
pub const FORMAT: &str = "--format=\x1e%H\x1f%h\x1f%ct\x1f%s\x1f%(trailers:key=Jonggrang-Task,valueonly,separator=%x1d)\x1f%(trailers:key=Jonggrang-Agent,valueonly,separator=%x1d)\x1f";

/// Parse `git log --numstat` in [`FORMAT`]: task commits only, in order.
pub fn parse_log(out: &str) -> Vec<TaskCommit> {
    let mut v = vec![];
    for rec in out.split('\x1e').filter(|r| !r.trim().is_empty()) {
        let p: Vec<&str> = rec.splitn(7, '\x1f').collect();
        if p.len() < 7 {
            continue;
        }
        let first = |s: &str| s.split('\x1d').next().unwrap_or("").trim().to_string();
        let subject = p[3].to_string();
        let task = Some(first(p[4]))
            .filter(|t| !t.is_empty())
            .or_else(|| task_of(&subject));
        let Some(task) = task else {
            continue;
        };
        let title = subject
            .strip_prefix(&format!("{task}:"))
            .map(|t| t.trim().to_string())
            .unwrap_or(subject.clone());
        let (mut added, mut removed, mut files) = (0, 0, 0);
        for l in p[6].lines() {
            let mut it = l.split('\t');
            let (Some(a), Some(r), Some(_)) = (it.next(), it.next(), it.next()) else {
                continue;
            };
            files += 1;
            added += a.parse::<usize>().unwrap_or(0);
            removed += r.parse::<usize>().unwrap_or(0);
        }
        v.push(TaskCommit {
            sha: p[0].to_string(),
            short: p[1].to_string(),
            task,
            title,
            agent: Some(first(p[5])).filter(|a| !a.is_empty()),
            time: p[2].trim().parse().unwrap_or(0),
            added,
            removed,
            files,
        });
    }
    v
}

/// `now`-relative age: `12s`, `5m`, `3h`, `2d`, `6w`.
pub fn age(now: i64, t: i64) -> String {
    let s = (now - t).max(0);
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        86400..1_209_600 => format!("{}d", s / 86400),
        _ => format!("{}w", s / 604_800),
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The task commits reachable from HEAD, newest first.
pub fn load(top: &Path) -> Vec<TaskCommit> {
    let n = format!("-n{LOG_LIMIT}");
    parse_log(&read_or_empty(
        top,
        &[
            "log",
            "--no-color",
            "--no-ext-diff",
            "--numstat",
            FORMAT,
            &n,
            "HEAD",
            "--",
        ],
    ))
}

/// HEAD's sha, if there is one.
pub fn head(top: &Path) -> Option<String> {
    read(top, &["rev-parse", "--verify", "-q", "HEAD"]).map(|s| s.trim().to_string())
}

/// A commit's diff, with a short header the diff view shows as preamble.
pub fn commit_diff(top: &Path, c: &TaskCommit) -> String {
    let fmt = format!(
        "--format=commit %H%nTask:   {}{}%nDate:   %ad%n%n    %s",
        c.task,
        c.agent
            .as_deref()
            .map(|a| format!("  ·  agent {a}"))
            .unwrap_or_default()
    );
    read_or_empty(
        top,
        &[
            "show",
            "--no-color",
            "--no-ext-diff",
            "--date=format:%Y-%m-%d %H:%M",
            &fmt,
            &c.sha,
            "--",
        ],
    )
}

/// The working tree against HEAD, untracked text files included.
pub fn uncommitted_diff(top: &Path) -> String {
    let mut out = if head(top).is_some() {
        read_or_empty(top, &["diff", "--no-color", "--no-ext-diff", "HEAD", "--"])
    } else {
        read_or_empty(
            top,
            &["diff", "--no-color", "--no-ext-diff", "--cached", "--"],
        )
    };
    let others = read_or_empty(top, &["ls-files", "--others", "--exclude-standard", "-z"]);
    for rel in others
        .split('\0')
        .filter(|s| !s.is_empty())
        .take(UNTRACKED_FILES)
    {
        let p = top.join(rel);
        let small = std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= UNTRACKED_MAX);
        if !small {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&p) {
            out.push_str(&crate::git::added_diff(rel, &text));
        }
    }
    out
}

/// The list's state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub entries: Vec<Entry>,
    pub sel: usize,
    pub scroll: usize,
    /// HEAD when the list was read.
    pub head: Option<String>,
    pub dirty: bool,
    /// The key of the entry the diff shows.
    pub shown: Option<String>,
    /// A task to select once the list has it (`jonggrang files --changes`
    /// asked for it, or the board's `d`).
    pub want: Option<String>,
    /// The list was read at least once.
    pub loaded: bool,
    /// A fixed "now" for ages (tests); `None` is the clock.
    pub clock: Option<i64>,
}

impl Changes {
    /// Rebuild the list from `commits`, keeping the selected entry.
    pub fn set(&mut self, commits: Vec<TaskCommit>, dirty: bool, head: Option<String>) {
        let keep = self.entries.get(self.sel).map(|e| e.key().to_string());
        self.entries = dirty
            .then_some(Entry::Uncommitted)
            .into_iter()
            .chain(commits.into_iter().map(Entry::Commit))
            .collect();
        self.dirty = dirty;
        self.head = head;
        self.loaded = true;
        self.sel = keep
            .and_then(|k| self.entries.iter().position(|e| e.key() == k))
            .unwrap_or(0);
        if let Some(t) = self.want.clone() {
            if self.select_task(&t) {
                self.want = None;
            }
        }
    }

    /// Select the newest commit of `task`. False when there is none.
    pub fn select_task(&mut self, task: &str) -> bool {
        match self
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Commit(c) if c.task == task))
        {
            Some(i) => {
                self.sel = i;
                true
            }
            None => false,
        }
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.entries.get(self.sel)
    }

    /// Keep the selection inside `h` visible rows.
    pub fn follow(&mut self, h: usize) {
        let h = h.max(1);
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + h {
            self.scroll = self.sel + 1 - h;
        }
        self.scroll = self.scroll.min(self.entries.len().saturating_sub(h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(sha: &str, t: i64, subject: &str, task: &str, agent: &str, stat: &str) -> String {
        format!(
            "\x1e{sha}\x1f{}\x1f{t}\x1f{subject}\x1f{task}\x1f{agent}\x1f\n\n{stat}",
            &sha[..4]
        )
    }

    #[test]
    fn parses_task_commits_only() {
        let out = [
            rec(
                "aaaa1111",
                100,
                "fix-login: Fix the login form",
                "fix-login",
                "worker-2\x1dworker-9",
                "3\t1\tsrc/a.rs\n-\t-\tlogo.png\n10\t0\tsrc/b.rs\n",
            ),
            rec(
                "bbbb2222",
                90,
                "chore: bump deps",
                "",
                "",
                "1\t1\tCargo.lock\n",
            ),
            rec("cccc3333", 80, "t7: Old style subject", "", "", "2\t2\tx\n"),
        ]
        .concat();
        let v = parse_log(&out);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].task, "fix-login");
        assert_eq!(v[0].title, "Fix the login form");
        assert_eq!(v[0].agent.as_deref(), Some("worker-2"));
        assert_eq!((v[0].added, v[0].removed, v[0].files), (13, 1, 3));
        assert_eq!(v[0].short, "aaaa");
        assert_eq!(v[0].time, 100);
        assert_eq!(v[1].task, "t7");
        assert_eq!(v[1].title, "Old style subject");
        assert_eq!(v[1].agent, None);
    }

    #[test]
    fn ages() {
        assert_eq!(age(100, 70), "30s");
        assert_eq!(age(1000, 100), "15m");
        assert_eq!(age(10_000, 0), "2h");
        assert_eq!(age(300_000, 0), "3d");
        assert_eq!(age(5_000_000, 0), "8w");
        assert_eq!(age(0, 50), "0s");
    }

    fn commit(sha: &str, task: &str) -> TaskCommit {
        TaskCommit {
            sha: sha.into(),
            short: sha.into(),
            task: task.into(),
            title: "x".into(),
            agent: None,
            time: 0,
            added: 0,
            removed: 0,
            files: 0,
        }
    }

    #[test]
    fn uncommitted_is_pinned_and_the_selection_survives_a_refresh() {
        let mut c = Changes::default();
        c.set(vec![commit("b", "t2"), commit("a", "t1")], false, None);
        assert_eq!(c.entries.len(), 2);
        c.sel = 1;
        // A new commit and a dirty tree: the same commit stays selected.
        c.set(
            vec![commit("c", "t3"), commit("b", "t2"), commit("a", "t1")],
            true,
            None,
        );
        assert_eq!(c.entries[0], Entry::Uncommitted);
        assert_eq!(c.selected().unwrap().key(), "a");
        // A wanted task is selected once it shows up.
        c.want = Some("t4".into());
        c.set(vec![commit("c", "t3")], true, None);
        assert_eq!(c.want.as_deref(), Some("t4"));
        c.set(vec![commit("d", "t4"), commit("c", "t3")], false, None);
        assert_eq!(c.want, None);
        assert_eq!(c.selected().unwrap().key(), "d");
    }

    #[test]
    fn follow_keeps_the_selection_visible() {
        let mut c = Changes::default();
        c.set(
            (0..20).map(|i| commit(&i.to_string(), "t")).collect(),
            false,
            None,
        );
        c.sel = 15;
        c.follow(5);
        assert_eq!(c.scroll, 11);
        c.sel = 2;
        c.follow(5);
        assert_eq!(c.scroll, 2);
    }
}

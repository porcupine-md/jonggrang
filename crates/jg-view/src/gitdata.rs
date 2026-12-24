//! The Git view's data: `status --porcelain=v2`, branches, stashes, the
//! commit graph, and the git commands it runs (staging, commits, network).
//!
//! Reads use `--no-optional-locks`. Every command runs with
//! `GIT_EDITOR=true` (nothing ever opens an editor), stdin closed unless a
//! message is piped, and network commands with `GIT_TERMINAL_PROMPT=0` (and
//! ssh in batch mode) so a missing credential fails instead of hanging.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Which list a changed file is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Conflicts,
    Staged,
    Changes,
    Untracked,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Conflicts => "Conflicts",
            Section::Staged => "Staged",
            Section::Changes => "Changes",
            Section::Untracked => "Untracked",
        }
    }
}

/// One changed file in one section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Relative to the repository top.
    pub path: String,
    /// The source of a rename/copy.
    pub orig: Option<String>,
    /// Status letter for this section (`M`, `A`, `D`, `R`, `T`, `?`, `U`…).
    pub code: char,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Head {
    /// `None` when detached (or no repository).
    pub branch: Option<String>,
    /// Commit id; `None` before the first commit.
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// `MERGING`, `REBASING`, `CHERRY-PICKING`, `REVERTING`, `BISECTING`.
    pub state: Option<&'static str>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub head: Head,
    pub staged: Vec<Entry>,
    pub changes: Vec<Entry>,
    pub untracked: Vec<Entry>,
    pub conflicts: Vec<Entry>,
}

impl Status {
    pub fn section(&self, s: Section) -> &[Entry] {
        match s {
            Section::Conflicts => &self.conflicts,
            Section::Staged => &self.staged,
            Section::Changes => &self.changes,
            Section::Untracked => &self.untracked,
        }
    }
}

/// Parse `git status --porcelain=v2 --branch -z`.
pub fn parse_status_v2(z: &[u8]) -> Status {
    let mut st = Status::default();
    let mut fields = z.split(|b| *b == 0).filter(|f| !f.is_empty());
    while let Some(f) = fields.next() {
        let f = String::from_utf8_lossy(f).into_owned();
        if let Some(h) = f.strip_prefix("# ") {
            let (k, v) = h.split_once(' ').unwrap_or((h, ""));
            match k {
                "branch.oid" if v != "(initial)" => st.head.oid = Some(v.to_string()),
                "branch.head" if v != "(detached)" => st.head.branch = Some(v.to_string()),
                "branch.upstream" => st.head.upstream = Some(v.to_string()),
                "branch.ab" => {
                    for p in v.split_whitespace() {
                        if let Some(n) = p.strip_prefix('+') {
                            st.head.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = p.strip_prefix('-') {
                            st.head.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let kind = f.chars().next().unwrap_or(' ');
        let xy = |f: &str| -> (char, char) {
            let mut c = f[2..].chars();
            (c.next().unwrap_or('.'), c.next().unwrap_or('.'))
        };
        match kind {
            '1' | '2' => {
                let n = if kind == '1' { 9 } else { 10 };
                let parts: Vec<&str> = f.splitn(n, ' ').collect();
                let Some(path) = parts.get(n - 1) else {
                    continue;
                };
                let orig = if kind == '2' {
                    fields
                        .next()
                        .map(|o| String::from_utf8_lossy(o).into_owned())
                } else {
                    None
                };
                let (x, y) = xy(&f);
                if x != '.' {
                    st.staged.push(Entry {
                        path: path.to_string(),
                        orig: orig.clone(),
                        code: x,
                    });
                }
                if y != '.' {
                    st.changes.push(Entry {
                        path: path.to_string(),
                        orig: None,
                        code: y,
                    });
                }
            }
            'u' => {
                let parts: Vec<&str> = f.splitn(11, ' ').collect();
                if let Some(path) = parts.get(10) {
                    st.conflicts.push(Entry {
                        path: path.to_string(),
                        orig: None,
                        code: 'U',
                    });
                }
            }
            '?' => st.untracked.push(Entry {
                path: f[2..].to_string(),
                orig: None,
                code: '?',
            }),
            _ => {}
        }
    }
    for v in [
        &mut st.staged,
        &mut st.changes,
        &mut st.untracked,
        &mut st.conflicts,
    ] {
        v.sort_by(|a, b| a.path.cmp(&b.path));
    }
    st
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// Short name (`main`, `origin/main`).
    pub name: String,
    pub remote: bool,
    pub head: bool,
    pub upstream: Option<String>,
    /// `ahead 1, behind 2`, `gone`, or empty.
    pub track: String,
    pub subject: String,
}

/// Parse `for-each-ref` lines `%(HEAD)\x1f%(refname)\x1f%(refname:short)\x1f
/// %(upstream:short)\x1f%(upstream:track,nobracket)\x1f%(subject)`. Local
/// branches first (the current one on top), then remotes; `*/HEAD` skipped.
pub fn parse_branches(out: &str) -> Vec<Branch> {
    let mut v: Vec<Branch> = out
        .lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('\x1f').collect();
            if p.len() < 6 || p[1].ends_with("/HEAD") {
                return None;
            }
            Some(Branch {
                head: p[0] == "*",
                remote: p[1].starts_with("refs/remotes/"),
                name: p[2].to_string(),
                upstream: Some(p[3].to_string()).filter(|s| !s.is_empty()),
                track: p[4].to_string(),
                subject: p[5].to_string(),
            })
        })
        .collect();
    v.sort_by_key(|b| (b.remote, !b.head));
    v
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    /// `stash@{0}`.
    pub name: String,
    pub subject: String,
}

pub fn parse_stashes(out: &str) -> Vec<Stash> {
    out.lines()
        .filter_map(|l| {
            let (n, s) = l.split_once('\x1f')?;
            Some(Stash {
                name: n.to_string(),
                subject: s.to_string(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    Head,
    Local,
    Remote,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub short: String,
    pub refs: Vec<(RefKind, String)>,
    pub author: String,
    pub subject: String,
    /// `Co-authored-by:` names (no emails).
    pub coauthors: Vec<String>,
    /// `Jonggrang-Agent:` trailer of a jonggrang task commit.
    pub agent: Option<String>,
    /// jonggrang task id from a `tN: title` subject.
    pub task: Option<String>,
}

/// One row of `git log --graph`: graph prefix, and the commit when the row
/// has one (connector rows have none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRow {
    pub graph: String,
    pub commit: Option<Commit>,
}

/// The `--format` [`parse_log`] reads (after the graph prefix).
pub const LOG_FORMAT: &str =
    "--format=\x1f%H\x1f%h\x1f%D\x1f%an\x1f%s\x1f%(trailers:key=Co-authored-by,valueonly,separator=%x1e)\x1f%(trailers:key=Jonggrang-Task,valueonly,separator=%x1e)\x1f%(trailers:key=Jonggrang-Agent,valueonly,separator=%x1e)";

/// A jonggrang task commit subject is `<task id>: <title>`, ids `t1`, `t12`…
pub fn task_of(subject: &str) -> Option<String> {
    let (id, _) = subject.split_once(':')?;
    let digits = id.strip_prefix('t')?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())).then(|| id.to_string())
}

fn parse_refs(d: &str) -> Vec<(RefKind, String)> {
    let mut out = Vec::new();
    for r in d.split(", ").filter(|s| !s.is_empty()) {
        if let Some(b) = r.strip_prefix("HEAD -> ") {
            out.push((RefKind::Head, "HEAD".to_string()));
            out.push((
                RefKind::Local,
                b.trim_start_matches("refs/heads/").to_string(),
            ));
        } else if r == "HEAD" {
            out.push((RefKind::Head, "HEAD".into()));
        } else if let Some(t) = r.strip_prefix("tag: ") {
            out.push((RefKind::Tag, t.trim_start_matches("refs/tags/").to_string()));
        } else if let Some(b) = r.strip_prefix("refs/heads/") {
            out.push((RefKind::Local, b.to_string()));
        } else if let Some(b) = r.strip_prefix("refs/remotes/") {
            if !b.ends_with("/HEAD") {
                out.push((RefKind::Remote, b.to_string()));
            }
        } else if r != "refs/stash" {
            out.push((RefKind::Local, r.to_string()));
        }
    }
    out
}

/// Parse `git log --graph` output in [`LOG_FORMAT`].
pub fn parse_log(out: &str) -> Vec<LogRow> {
    out.lines()
        .map(|l| match l.split_once('\x1f') {
            None => LogRow {
                graph: l.trim_end().to_string(),
                commit: None,
            },
            Some((graph, rest)) => {
                let p: Vec<&str> = rest.split('\x1f').collect();
                let get = |i: usize| p.get(i).copied().unwrap_or("").to_string();
                let subject = get(4);
                let coauthors = get(5)
                    .split('\x1e')
                    .map(|s| s.split('<').next().unwrap_or("").trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                let first = |i: usize| {
                    let v = get(i);
                    let v = v.split('\x1e').next().unwrap_or("").trim().to_string();
                    (!v.is_empty()).then_some(v)
                };
                LogRow {
                    graph: graph.trim_end().to_string(),
                    commit: Some(Commit {
                        sha: get(0),
                        short: get(1),
                        refs: parse_refs(&get(2)),
                        author: get(3),
                        task: first(6).or_else(|| task_of(&subject)),
                        agent: first(7),
                        subject,
                        coauthors,
                    }),
                }
            }
        })
        .collect()
}

/// A git command in `top`: no pager, no editor, no colors, C locale.
pub fn cmd(top: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C").arg(top);
    c.env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", "true")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0");
    c.stdin(Stdio::null());
    c
}

/// Network commands never prompt: no terminal credential prompt, ssh in
/// batch mode (unless the user configured their own ssh command).
pub fn network_env(c: &mut Command, top: &Path) {
    c.env("GIT_TERMINAL_PROMPT", "0");
    c.env("GCM_INTERACTIVE", "never");
    let own_ssh = std::env::var_os("GIT_SSH_COMMAND").is_some()
        || std::env::var_os("GIT_SSH").is_some()
        || read(top, &["config", "--get", "core.sshCommand"]).is_some_and(|s| !s.trim().is_empty());
    if !own_ssh {
        c.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
}

/// Run a read command: stdout when it succeeds.
pub fn read(top: &Path, args: &[&str]) -> Option<String> {
    let o = cmd(top)
        .arg("--no-optional-locks")
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Stdout of a read command, empty on failure.
pub fn read_or_empty(top: &Path, args: &[&str]) -> String {
    read(top, args).unwrap_or_default()
}

/// One step of an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// `git <args>`, with optional stdin.
    Git(Vec<String>, Option<String>),
    /// Delete a path in the work tree (untracked file or folder).
    Remove(PathBuf),
    /// Append a line to a file (`.gitignore`).
    Append(PathBuf, String),
}

pub fn git_step(args: &[&str]) -> Step {
    Step::Git(args.iter().map(|s| s.to_string()).collect(), None)
}

/// Run steps in order; stop at the first failure. Ok(output) / Err(output),
/// where output is stdout + stderr of the git commands.
pub fn run_steps(top: &Path, steps: &[Step], network: bool) -> Result<String, String> {
    let mut all = String::new();
    for s in steps {
        match s {
            Step::Git(args, input) => {
                let mut c = cmd(top);
                c.args(args);
                if network {
                    network_env(&mut c, top);
                }
                if input.is_some() {
                    c.stdin(Stdio::piped());
                }
                c.stdout(Stdio::piped()).stderr(Stdio::piped());
                let mut child = c.spawn().map_err(|e| format!("cannot run git: {e}"))?;
                if let Some(i) = input {
                    use std::io::Write;
                    if let Some(mut w) = child.stdin.take() {
                        let _ = w.write_all(i.as_bytes());
                    }
                }
                let o = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
                all.push_str(&String::from_utf8_lossy(&o.stdout));
                all.push_str(&String::from_utf8_lossy(&o.stderr));
                if !o.status.success() {
                    if all.trim().is_empty() {
                        all = format!("git {} failed ({})", args.join(" "), o.status);
                    }
                    return Err(all);
                }
            }
            Step::Remove(p) => {
                let r = if p.is_dir() && !p.is_symlink() {
                    std::fs::remove_dir_all(p)
                } else {
                    std::fs::remove_file(p)
                };
                r.map_err(|e| format!("cannot remove {}: {e}", p.display()))?;
            }
            Step::Append(p, line) => {
                let mut s = std::fs::read_to_string(p).unwrap_or_default();
                if !s.is_empty() && !s.ends_with('\n') {
                    s.push('\n');
                }
                s.push_str(line);
                s.push('\n');
                std::fs::write(p, s).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
            }
        }
    }
    Ok(all)
}

/// Repository facts the view needs once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoDirs {
    pub top: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
}

impl RepoDirs {
    pub fn discover(dir: &Path) -> Option<RepoDirs> {
        let out = read(
            dir,
            &[
                "rev-parse",
                "--show-toplevel",
                "--absolute-git-dir",
                "--git-common-dir",
            ],
        )?;
        let mut l = out.lines();
        let top = PathBuf::from(l.next()?);
        let git_dir = PathBuf::from(l.next()?);
        let c = PathBuf::from(l.next()?);
        let common_dir = if c.is_absolute() { c } else { top.join(c) };
        Some(RepoDirs {
            top,
            git_dir,
            common_dir,
        })
    }

    /// Files whose mtimes change when git state does (index, HEAD, refs,
    /// stash, merge/rebase): polled for auto-refresh.
    pub fn stamp_paths(&self) -> Vec<PathBuf> {
        let g = &self.git_dir;
        let c = &self.common_dir;
        vec![
            g.join("index"),
            g.join("HEAD"),
            g.join("logs/HEAD"),
            g.join("MERGE_HEAD"),
            g.join("rebase-merge"),
            g.join("rebase-apply"),
            g.join("CHERRY_PICK_HEAD"),
            c.join("packed-refs"),
            c.join("refs/heads"),
            c.join("refs/remotes"),
            c.join("refs/stash"),
            c.join("logs/refs/stash"),
            c.join("FETCH_HEAD"),
        ]
    }

    pub fn state(&self) -> Option<&'static str> {
        let g = &self.git_dir;
        if g.join("rebase-merge").exists() || g.join("rebase-apply").exists() {
            Some("REBASING")
        } else if g.join("MERGE_HEAD").exists() {
            Some("MERGING")
        } else if g.join("CHERRY_PICK_HEAD").exists() {
            Some("CHERRY-PICKING")
        } else if g.join("REVERT_HEAD").exists() {
            Some("REVERTING")
        } else if g.join("BISECT_LOG").exists() {
            Some("BISECTING")
        } else {
            None
        }
    }

    pub fn status(&self) -> Status {
        let o = cmd(&self.top)
            .args([
                "--no-optional-locks",
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=all",
            ])
            .stderr(Stdio::null())
            .output();
        let mut st = match o {
            Ok(o) if o.status.success() => parse_status_v2(&o.stdout),
            _ => Status::default(),
        };
        st.head.state = self.state();
        st
    }

    pub fn branches(&self) -> Vec<Branch> {
        parse_branches(&read_or_empty(
            &self.top,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(HEAD)\x1f%(refname)\x1f%(refname:short)\x1f%(upstream:short)\x1f%(upstream:track,nobracket)\x1f%(subject)",
                "refs/heads",
                "refs/remotes",
            ],
        ))
    }

    pub fn stashes(&self) -> Vec<Stash> {
        parse_stashes(&read_or_empty(
            &self.top,
            &["stash", "list", "--format=%gd\x1f%gs"],
        ))
    }

    /// The commit graph of `rev` (`None`: HEAD and every local branch).
    pub fn log(&self, rev: Option<&str>, limit: usize) -> Vec<LogRow> {
        let n = format!("-n{limit}");
        let mut args = vec![
            "log",
            "--graph",
            "--topo-order",
            "--decorate=full",
            "--color=never",
            LOG_FORMAT,
            &n,
        ];
        match rev {
            Some(r) => args.push(r),
            None => args.extend(["HEAD", "--branches"]),
        }
        args.push("--");
        parse_log(&read_or_empty(&self.top, &args))
    }

    pub fn has_head(&self) -> bool {
        read(&self.top, &["rev-parse", "--verify", "-q", "HEAD"]).is_some()
    }

    pub fn remotes(&self) -> Vec<String> {
        read_or_empty(&self.top, &["remote"])
            .lines()
            .map(String::from)
            .collect()
    }
}

/// A short hint for a failed network command.
pub fn network_hint(err: &str) -> Option<&'static str> {
    let e = err.to_lowercase();
    if e.contains("terminal prompts disabled")
        || e.contains("could not read username")
        || e.contains("authentication failed")
        || e.contains("invalid username or password")
    {
        Some("git needs credentials it cannot ask for here: run `gh auth login` (or set up a credential helper) and try again")
    } else if e.contains("permission denied (publickey")
        || e.contains("host key verification failed")
        || e.contains("could not read from remote repository")
    {
        Some("ssh could not authenticate: check `ssh -T git@<host>`, your ssh-agent keys and known_hosts")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_v2() {
        let z = b"# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
1 M. N... 100644 100644 100644 a b src/a b.rs\0\
1 .M N... 100644 100644 100644 a b x.rs\0\
1 MM N... 100644 100644 100644 a b both.rs\0\
2 R. N... 100644 100644 100644 a b R100 new.rs\0old.rs\0\
u UU N... 100644 100644 100644 100644 a b c conf.rs\0\
? notes/todo.md\0";
        let s = parse_status_v2(z);
        assert_eq!(s.head.branch.as_deref(), Some("main"));
        assert_eq!(s.head.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.head.ahead, s.head.behind), (2, 1));
        let p = |v: &[Entry]| v.iter().map(|e| e.path.clone()).collect::<Vec<_>>();
        assert_eq!(p(&s.staged), ["both.rs", "new.rs", "src/a b.rs"]);
        assert_eq!(s.staged[1].orig.as_deref(), Some("old.rs"));
        assert_eq!(s.staged[1].code, 'R');
        assert_eq!(p(&s.changes), ["both.rs", "x.rs"]);
        assert_eq!(p(&s.conflicts), ["conf.rs"]);
        assert_eq!(p(&s.untracked), ["notes/todo.md"]);
        let d = parse_status_v2(b"# branch.oid (initial)\0# branch.head (detached)\0");
        assert_eq!(d.head, Head::default());
    }

    #[test]
    fn log_reads_jonggrang_trailers() {
        let out = "* \x1fabc\x1fab\x1f\x1fAda\x1freadme: README\x1fjonggrang-dev <koko@jonggrang.dev>\x1freadme\x1fworker-2\n";
        let c = parse_log(out)[0].commit.clone().unwrap();
        assert_eq!(c.task.as_deref(), Some("readme"));
        assert_eq!(c.agent.as_deref(), Some("worker-2"));
        assert_eq!(
            crate::gitdraw::agent_label(&c, &Default::default()).as_deref(),
            Some("readme worker-2")
        );
    }

    #[test]
    fn log_graph_rows() {
        let out = "* \x1fabc123\x1fabc\x1fHEAD -> refs/heads/main, refs/remotes/origin/main, tag: refs/tags/v1\x1fAda\x1ft3: Todo CLI\x1fclaude-1 <c@x>\x1ebot <b@x>\n|\\  \n| * \x1fdef\x1fde\x1frefs/heads/feat\x1fBob\x1ffix: y\x1f\n";
        let rows = parse_log(out);
        assert_eq!(rows.len(), 3);
        let c = rows[0].commit.as_ref().unwrap();
        assert_eq!(rows[0].graph, "*");
        assert_eq!(c.task.as_deref(), Some("t3"));
        assert_eq!(c.coauthors, ["claude-1", "bot"]);
        assert_eq!(
            c.refs,
            vec![
                (RefKind::Head, "HEAD".into()),
                (RefKind::Local, "main".into()),
                (RefKind::Remote, "origin/main".into()),
                (RefKind::Tag, "v1".into()),
            ]
        );
        assert!(rows[1].commit.is_none());
        assert_eq!(rows[1].graph, "|\\");
        assert_eq!(rows[2].commit.as_ref().unwrap().task, None);
        assert_eq!(task_of("t12: x").as_deref(), Some("t12"));
        assert_eq!(task_of("test: x"), None);
    }

    #[test]
    fn network_hints() {
        let h = network_hint(
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
        );
        assert!(h.unwrap().contains("gh auth login"));
        let h = network_hint("git@github.com: Permission denied (publickey).");
        assert!(h.unwrap().contains("ssh"));
        assert_eq!(
            network_hint("fatal: unable to access: Could not connect"),
            None
        );
    }

    #[test]
    fn branches_order() {
        let out = " \x1frefs/heads/feat\x1ffeat\x1f\x1f\x1fwip\n*\x1frefs/heads/main\x1fmain\x1forigin/main\x1fahead 1\x1finit\n \x1frefs/remotes/origin/HEAD\x1forigin/HEAD\x1f\x1f\x1finit\n \x1frefs/remotes/origin/main\x1forigin/main\x1f\x1f\x1finit\n";
        let b = parse_branches(out);
        let names: Vec<&str> = b.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["main", "feat", "origin/main"]);
        assert!(b[0].head && b[2].remote);
        assert_eq!(b[0].track, "ahead 1");
    }
}

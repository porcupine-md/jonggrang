//! Noticing that the `jonggrang` binary was replaced under a running server.
//!
//! `scripts/install.sh` swaps `~/.local/bin/jonggrang` for a new file while
//! every agent's `jonggrang mcp` keeps running the old, deleted inode. Such a
//! server would run old code (task_done's commit logic included) and, on
//! Linux, `current_exe()` turns into `"/…/jonggrang (deleted)"`. The server
//! records the exe's identity at startup and re-stats the path (throttled) on
//! each tool call; once it changed, the server is stale for good.
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Prefix line on every tool result of a stale server, and the refusal text
/// of `task_done`.
pub const STALE_WARNING: &str = "⚠ jonggrang was reinstalled after this agent started; this agent still runs the old binary. The board restarts it once it is idle (auto_restart_stale), or the lead can: agent_stop + agent_restart.";

/// Suffix Linux appends to `/proc/self/exe` once the file was unlinked.
const DELETED_SUFFIX: &str = " (deleted)";

/// The usable path of a (possibly replaced) executable: `p` without a
/// trailing " (deleted)" when that file exists, `p` itself when it exists,
/// else `None`.
pub fn live_exe(p: &Path) -> Option<PathBuf> {
    if let Some(stripped) = p.to_str().and_then(|s| s.strip_suffix(DELETED_SUFFIX)) {
        let q = PathBuf::from(stripped);
        return q.is_file().then_some(q);
    }
    p.is_file().then(|| p.to_path_buf())
}

/// What identifies one file at a path: a reinstall changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    dev: u64,
    ino: u64,
    mtime: Option<SystemTime>,
    len: u64,
}

fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (m.dev(), m.ino())
    };
    #[cfg(not(unix))]
    let (dev, ino) = (0, 0);
    Some(Stamp {
        dev,
        ino,
        mtime: m.modified().ok(),
        len: m.len(),
    })
}

/// Asks a binary for its `--version` line (tests inject a fake).
pub type VersionProbe = Box<dyn Fn(&Path) -> Option<String>>;

/// Watches one exe path for replacement.
pub struct ExeWatch {
    path: Option<PathBuf>,
    version_of: VersionProbe,
    initial: Option<Stamp>,
    every: Duration,
    last: Cell<Option<Instant>>,
    stale: Cell<bool>,
    told: Cell<bool>,
}

/// Default re-stat interval: a stat per tool call is cheap, but there is no
/// need for more than one every few seconds.
pub const CHECK_EVERY: Duration = Duration::from_secs(3);

impl ExeWatch {
    /// Watch the running executable (resolved like [`live_exe`]).
    pub fn current() -> Self {
        let path = std::env::current_exe().ok().and_then(|p| live_exe(&p));
        Self::at(path, CHECK_EVERY)
    }

    /// Watch `path` (None = watch nothing), re-statting at most every `every`.
    pub fn at(path: Option<PathBuf>, every: Duration) -> Self {
        let initial = path.as_deref().and_then(stamp);
        ExeWatch {
            path,
            version_of: Box::new(version_line),
            initial,
            every,
            last: Cell::new(None),
            stale: Cell::new(false),
            told: Cell::new(false),
        }
    }

    /// Whether the binary was replaced since startup. A missing file (an
    /// install half done) is not taken as a change: the next check decides.
    pub fn is_stale(&self) -> bool {
        if self.stale.get() {
            return true;
        }
        let (Some(path), Some(initial)) = (self.path.as_deref(), self.initial) else {
            return false;
        };
        let now = Instant::now();
        if let Some(last) = self.last.get() {
            if now.duration_since(last) < self.every {
                return false;
            }
        }
        self.last.set(Some(now));
        if matches!(stamp(path), Some(s) if s != initial) {
            self.stale.set(true);
        }
        self.stale.get()
    }

    /// Use `probe` instead of running the binary for its version.
    #[cfg(test)]
    pub fn with_version_probe(mut self, probe: VersionProbe) -> Self {
        self.version_of = probe;
        self
    }

    /// May a stale server still run task_done? Asks the installed binary
    /// for its version and commit and compares them with this build's
    /// ([`judge`]); commit ancestry is checked with git in `repo`.
    pub fn installed_verdict(&self, repo: &Path) -> Verdict {
        let line = self.path.as_deref().and_then(|p| (self.version_of)(p));
        judge(&Build::running(), line.as_deref(), &|a, b| {
            is_ancestor(repo, a, b)
        })
    }

    /// True exactly once per stale server: time to tell the lead.
    pub fn first_notice(&self) -> bool {
        self.stale.get() && !self.told.replace(true)
    }
}

/// Whether a stale server's task_done may run, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The installed binary is this release or a newer one: the gate and
    /// commit code the old server runs is still current enough.
    Accept(String),
    /// Older, or not a jonggrang build this server can compare with.
    Refuse(String),
}

/// A `major.minor.patch[-pre]` version, ordered like semver (a pre-release
/// sorts before its release).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Ver {
    nums: (u64, u64, u64),
    release: bool,
    pre: String,
}

fn parse_ver(s: &str) -> Option<Ver> {
    let s = s.trim().trim_start_matches('v');
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, p.to_string()),
        None => (s, String::new()),
    };
    let core = core.split('+').next()?;
    let mut it = core.split('.').map(|n| n.parse::<u64>().ok());
    let nums = (it.next()??, it.next()??, it.next()??);
    if it.next().is_some() {
        return None;
    }
    Some(Ver {
        nums,
        release: pre.is_empty(),
        pre,
    })
}

/// The `<commit>[-dirty], ` part of `jonggrang --version` for this build
/// (empty outside a git checkout).
pub fn build_commit_label() -> String {
    Build::running().commit_label()
}

/// What a jonggrang binary says it is: release version, and the git commit
/// it was built from (None for a build outside a git checkout: a release
/// tarball or Homebrew) with its dirty flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    pub version: String,
    pub commit: Option<String>,
    pub dirty: bool,
}

impl Build {
    /// This binary (see build.rs).
    pub fn running() -> Build {
        let commit = env!("JG_BUILD_COMMIT");
        Build {
            version: env!("CARGO_PKG_VERSION").to_string(),
            commit: (!commit.is_empty()).then(|| commit.to_string()),
            dirty: env!("JG_BUILD_DIRTY") == "1",
        }
    }

    /// `jonggrang X.Y.Z (<commit>[-dirty], candi …)` or, without a commit,
    /// `jonggrang X.Y.Z (candi …)`.
    pub fn parse(line: &str) -> Option<Build> {
        let rest = line.trim().strip_prefix("jonggrang ")?;
        let (version, rest) = match rest.split_once(' ') {
            Some((v, r)) => (v, r),
            None => (rest, ""),
        };
        parse_ver(version)?;
        let inner = rest
            .trim()
            .strip_prefix('(')
            .and_then(|r| r.split(')').next())
            .unwrap_or("");
        let first = inner.split(',').next().unwrap_or("").trim();
        let (commit, dirty) = match first.strip_suffix("-dirty") {
            Some(c) => (c, true),
            None => (first, false),
        };
        let is_hash = commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit());
        Some(Build {
            version: version.trim_start_matches('v').to_string(),
            commit: is_hash.then(|| commit.to_string()),
            dirty: is_hash && dirty,
        })
    }

    /// The `(…)` part of `--version`: `<commit>[-dirty], ` when known.
    pub fn commit_label(&self) -> String {
        match &self.commit {
            Some(c) => format!("{c}{}, ", if self.dirty { "-dirty" } else { "" }),
            None => String::new(),
        }
    }

    fn describe(&self) -> String {
        match &self.commit {
            Some(c) => format!(
                "{} at {}{}",
                self.version,
                &c[..c.len().min(12)],
                if self.dirty { "-dirty" } else { "" }
            ),
            None => format!("{} (release build, no commit)", self.version),
        }
    }
}

/// Is commit `a` an ancestor of (or equal to) commit `b`, by git in `repo`?
/// None when git cannot tell (a commit or tag that repo does not have).
pub fn is_ancestor(repo: &Path, a: &str, b: &str) -> Option<bool> {
    let st = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["merge-base", "--is-ancestor", a, b])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    match st.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// Decide for a server running `running` whose installed binary answered
/// `--version` with `line` (None = no answer). `ancestor(a, b)`: is `a` an
/// ancestor of or equal to `b` (None: unknown to git).
///
/// - Newer release: accept. Older release: refuse.
/// - Same release, both built from git: accept when the installed commit is
///   the running one or a descendant of it; refuse when it is older or on
///   another line of history, or git does not know it (another project).
/// - Same release, one side without a commit (a release build, which is the
///   tag `v<version>`): compare against that tag instead. Both without:
///   the same release, accept.
///
/// Uncommitted changes (`-dirty`) are not comparable; they are named in the
/// reason but do not decide.
pub fn judge(
    running: &Build,
    line: Option<&str>,
    ancestor: &dyn Fn(&str, &str) -> Option<bool>,
) -> Verdict {
    let Some(line) = line else {
        return Verdict::Refuse("the installed jonggrang binary did not report a version".into());
    };
    let Some(installed) = Build::parse(line) else {
        return Verdict::Refuse(format!(
            "the installed binary is not a jonggrang build this server can compare with (`{}`)",
            line.trim()
        ));
    };
    let (Some(old), Some(new)) = (parse_ver(&running.version), parse_ver(&installed.version))
    else {
        return Verdict::Refuse(format!(
            "cannot compare versions (running {}, installed {})",
            running.version, installed.version
        ));
    };
    let (r, i) = (running.describe(), installed.describe());
    if new > old {
        return Verdict::Accept(format!(
            "the installed binary ({i}) is a newer release than this server ({r})"
        ));
    }
    if new < old {
        return Verdict::Refuse(format!(
            "the installed binary ({i}) is an OLDER release than this server ({r})"
        ));
    }
    let tag = format!("v{}", running.version);
    let (a, b) = match (&running.commit, &installed.commit) {
        (None, None) => {
            return Verdict::Accept(format!(
                "the installed binary ({i}) is the same release as this server ({r})"
            ))
        }
        (Some(rc), Some(ic)) if rc == ic => {
            return Verdict::Accept(format!(
                "the installed binary ({i}) is built from the same commit as this server ({r})"
            ))
        }
        (Some(rc), Some(ic)) => (rc.as_str(), ic.as_str()),
        (None, Some(ic)) => (tag.as_str(), ic.as_str()),
        (Some(rc), None) => (rc.as_str(), tag.as_str()),
    };
    match ancestor(a, b) {
        Some(true) => Verdict::Accept(format!(
            "the installed binary ({i}) is built from a later commit of this server's history ({r})"
        )),
        Some(false) => Verdict::Refuse(format!(
            "the installed binary ({i}) is the same release but an OLDER or different build than this server ({r})"
        )),
        None => Verdict::Refuse(format!(
            "git in this project does not know the commits of the installed binary ({i}) and this server ({r}), \
             so it may be a different project build"
        )),
    }
}

/// First line of `<exe> --version`, or None when it fails or hangs (5 s).
pub fn version_line(exe: &Path) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut child = Command::new(exe)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(st) if st.success() => break,
            Some(_) => return None,
            None if start.elapsed() > Duration::from_secs(5) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    out.lines().next().map(str::to_string)
}

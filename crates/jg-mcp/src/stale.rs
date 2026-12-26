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
    /// for its version and compares it with the running one ([`judge`]).
    pub fn installed_verdict(&self) -> Verdict {
        let line = self.path.as_deref().and_then(|p| (self.version_of)(p));
        judge(env!("CARGO_PKG_VERSION"), line.as_deref())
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

/// Decide for a server running `running` whose installed binary answered
/// `--version` with `line` (`jonggrang X.Y.Z …`; None = no answer).
pub fn judge(running: &str, line: Option<&str>) -> Verdict {
    let Some(line) = line else {
        return Verdict::Refuse("the installed jonggrang binary did not report a version".into());
    };
    let mut words = line.split_whitespace();
    let installed = match (words.next(), words.next()) {
        (Some("jonggrang"), Some(v)) => v,
        _ => {
            return Verdict::Refuse(format!(
                "the installed binary is not a jonggrang build this server can compare with (`{}`)",
                line.trim()
            ))
        }
    };
    let (Some(old), Some(new)) = (parse_ver(running), parse_ver(installed)) else {
        return Verdict::Refuse(format!(
            "cannot compare versions (running {running}, installed {installed})"
        ));
    };
    if new >= old {
        Verdict::Accept(format!(
            "the installed binary ({installed}) is the same or a newer release than this server ({running})"
        ))
    } else {
        Verdict::Refuse(format!(
            "the installed binary ({installed}) is OLDER than this server ({running})"
        ))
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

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

/// Watches one exe path for replacement.
pub struct ExeWatch {
    path: Option<PathBuf>,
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

    /// True exactly once per stale server: time to tell the lead.
    pub fn first_notice(&self) -> bool {
        self.stale.get() && !self.told.replace(true)
    }
}

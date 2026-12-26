//! A real binary swap under a running `jonggrang watch` (the board's
//! orchestrator loop without a terminal): the installer's rename leaves the
//! process on a deleted inode, and it must re-exec the new file at the same
//! path on its next round, also when started as plain `jonggrang` via
//! `PATH` (argv[0] without a directory).
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn cmd(root: &Path, exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        // Never reach the user's candi.
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("CANDI_SESSION")
        .env_remove("HERDR_SOCKET_PATH")
        .env_remove("JONGGRANG_BIN")
        .env_remove("JG_BOARD_REEXEC");
    c
}

/// A temp dir under cargo's target dir, not /tmp: each test writes two
/// copies of the debug binary (hundreds of MB), and with three tests at
/// once a per-user quota on a tmpfs /tmp can run out. The board's ledger
/// writes then fail silently and the waits below time out.
fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

fn project() -> tempfile::TempDir {
    let d = tempdir();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(d.path())
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "T"]);
    let o = cmd(d.path(), Path::new(BIN))
        .args(["up", "--no-start"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    d
}

/// Install `BIN` at `dst` as an installer does: write a temp file next to
/// it and rename it over (a new inode). `extra` text makes the build differ.
///
/// The copy runs in a `sh` child, never in this process: an executable
/// written here is open for writing while sibling test threads fork (git,
/// `script`, the board itself), and each forked child keeps that fd until it
/// execs. Exec'ing the file in that window fails with ETXTBSY ("Text file
/// busy"): CI hit it as a spawn panic, and inside `script` as a board that
/// never started (a silent first-round timeout). A child's fds are not
/// inherited by this process's forks, and it has exited before we exec.
fn install(dst: &Path, extra: &str) {
    let tmp = dst.with_extension("tmp");
    let o = Command::new("sh")
        .args([
            "-c",
            r#"cat "$1" > "$2" && printf %s "$3" >> "$2" && chmod 755 "$2" && mv -f "$2" "$4""#,
            "install",
        ])
        .arg(BIN)
        .arg(&tmp)
        .arg(extra)
        .arg(dst)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "install: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// How many `kind` events the ledger holds. Read straight from the SQLite
/// file: a `jonggrang events` process per poll is slow on a loaded machine.
/// The board may be writing (or not have created the table yet): that
/// counts as 0 and the next poll tries again.
fn events(root: &Path, kind: &str) -> usize {
    let db = root.join(".jonggrang").join("state.db");
    let Ok(c) = rusqlite::Connection::open_with_flags(
        &db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return 0;
    };
    let _ = c.busy_timeout(Duration::from_secs(5));
    c.query_row("SELECT COUNT(*) FROM events WHERE kind = ?1", [kind], |r| {
        r.get::<_, i64>(0)
    })
    .map_or(0, |n| n as usize)
}

/// Poll `ok` until it holds, failing fast (with the board's output) when
/// the board process exits. Budgets are generous on purpose: polls return
/// as soon as the condition holds, and a loaded machine (several agents and
/// cargo builds) can take tens of seconds to start a debug binary in a pty.
fn wait_for(what: &str, secs: u64, child: &mut Kill, log: &Path, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if ok() {
            return;
        }
        if let Ok(Some(st)) = child.0.try_wait() {
            panic!(
                "the board exited ({st}) while waiting for {what}; output:\n{}",
                tail(log)
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!(
        "timed out after {secs}s waiting for {what}; output so far:\n{}",
        tail(log)
    );
}

/// The last 4 KiB of the board's output, for a failure message.
fn tail(log: &Path) -> String {
    let b = std::fs::read(log).unwrap_or_default();
    String::from_utf8_lossy(&b[b.len().saturating_sub(4096)..]).into_owned()
}

struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How the board process is started under test.
enum Run {
    Watch,
    WatchViaPath,
    /// `jonggrang board` (the TUI) in a pty from util-linux `script`.
    Board,
}

fn swap_under_watch(how: Run) {
    let proj = project();
    let root = proj.path();
    let bin = tempdir();
    let exe = bin.path().join("jonggrang");
    install(&exe, "");
    let mut c = if matches!(how, Run::WatchViaPath) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs = vec![bin.path().to_path_buf()];
        dirs.extend(std::env::split_paths(&path));
        let mut c = cmd(root, Path::new("jonggrang"));
        c.env("PATH", std::env::join_paths(dirs).unwrap());
        c
    } else {
        cmd(root, &exe)
    };
    if matches!(how, Run::Board) {
        let line = format!("{} board --interval 1", exe.display());
        let inner = std::mem::replace(&mut c, Command::new("script"));
        c.current_dir(root).args(["-qfec", &line, "/dev/null"]);
        for (k, v) in inner.get_envs() {
            match v {
                Some(v) => c.env(k, v),
                None => c.env_remove(k),
            };
        }
        c.env("TERM", "xterm-256color");
    } else {
        c.args(["watch", "--json", "--interval", "1"]);
    }
    // Output goes to a file so a board that dies or never starts says why
    // (under `script` its errors arrive on stdout, through the pty).
    let log = bin.path().join("board.log");
    let out = std::fs::File::create(&log).unwrap();
    let child = c
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .unwrap();
    let pid = child.id();
    let board_pid = || -> u32 {
        if !matches!(how, Run::Board) {
            return pid;
        }
        // `script` forks a shell that runs the board.
        let o = Command::new("pgrep")
            .args(["-f", &format!("{} board", exe.display())])
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .find(|p: &u32| {
                std::fs::read_to_string(format!("/proc/{p}/comm"))
                    .is_ok_and(|c| c.trim() == "jonggrang")
            })
            .expect("the board process")
    };
    let mut child = Kill(child);
    wait_for("the first watch round", 90, &mut child, &log, || {
        events(root, "board.self_watch") > 0
    });
    assert_eq!(events(root, "board.reexec"), 0);

    install(&exe, "new-build");
    wait_for("the re-exec on the new build", 90, &mut child, &log, || {
        events(root, "board.reexec") > 0
    });
    if cfg!(target_os = "linux") {
        let link: PathBuf = std::fs::read_link(format!("/proc/{}/exe", board_pid())).unwrap();
        assert_eq!(
            link,
            std::fs::canonicalize(&exe).unwrap(),
            "same pid, new file"
        );
    }
    // Once per build: no loop on the same one.
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(events(root, "board.reexec"), 1);
}

#[test]
fn watch_reexecs_after_a_rename_install() {
    swap_under_watch(Run::Watch);
}

#[test]
fn watch_started_via_path_reexecs_after_a_rename_install() {
    swap_under_watch(Run::WatchViaPath);
}

#[cfg(target_os = "linux")]
#[test]
fn tui_board_reexecs_after_a_rename_install() {
    let has_script = Command::new("script")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !has_script {
        eprintln!("skipped: util-linux `script` not found");
        return;
    }
    swap_under_watch(Run::Board);
}

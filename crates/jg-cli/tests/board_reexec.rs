//! A real binary swap under a running `jonggrang watch` (the board's
//! orchestrator loop without a terminal): the installer's rename leaves the
//! process on a deleted inode, and it must re-exec the new file at the same
//! path within a few seconds, also when started as plain `jonggrang` via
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

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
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
/// it and rename it over (a new inode). `extra` bytes make the build differ.
fn install(dst: &Path, extra: &[u8]) {
    let tmp = dst.with_extension("tmp");
    let mut body = std::fs::read(BIN).unwrap();
    body.extend_from_slice(extra);
    std::fs::write(&tmp, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::rename(&tmp, dst).unwrap();
}

fn events(root: &Path, kind: &str) -> usize {
    let o = cmd(root, Path::new(BIN))
        .args(["events", "--since", "0"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter(|l| l.contains(&format!("\"kind\":\"{kind}\"")))
        .count()
}

fn wait_for(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("timed out waiting for {what}");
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
    let bin = tempfile::tempdir().unwrap();
    let exe = bin.path().join("jonggrang");
    install(&exe, b"");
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
    let child = c
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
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
    let _guard = Kill(child);
    wait_for("the first watch round", 20, || {
        events(root, "board.self_watch") > 0
    });
    assert_eq!(events(root, "board.reexec"), 0);

    install(&exe, b"\0new-build");
    let t = Instant::now();
    wait_for("the re-exec on the new build", 10, || {
        events(root, "board.reexec") > 0
    });
    assert!(t.elapsed() < Duration::from_secs(10));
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

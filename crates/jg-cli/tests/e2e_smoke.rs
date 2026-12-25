//! The e2e runner on its first scenario, headless: `jonggrang e2e run
//! worker-flow --json` starts a real (throwaway) candi session with fake
//! harnesses and must PASS, and leave no sandbox, session or process behind.
//!
//! Several agents run this suite at once on a shared, busy machine, so:
//! - the run gets a private TMPDIR. Its sandbox lands there, and only
//!   processes of sandboxes under it are checked: other runs' live
//!   sandboxes in /tmp don't count;
//! - its timeouts get headroom (`e2e run --slow`). Waits are polled, so a
//!   quick machine is not slowed down;
//! - the leftover check waits, bounded, for exiting processes to go.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");
/// Timeout headroom for `e2e run` (`--slow`): step and scenario timeouts are
/// multiplied by this.
const SLOW: &str = "4";
/// How long the leftover check waits for a sandbox's processes to exit.
const EXIT_GRACE: Duration = Duration::from_secs(20);

fn scenarios() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e")
}

/// A fresh, short temp dir for one run, removed on drop. Keep it short: the
/// sandbox's candi client socket, `<tmp>/jg-e2e-<id>/config/candi-dev/
/// sessions/jg-e2e-<id>/candi-client.sock`, must fit macOS's 104-byte
/// `sun_path`, and macOS resolves /tmp to /private/tmp (8 more bytes).
struct PrivateTmp(PathBuf);

impl PrivateTmp {
    fn new() -> PrivateTmp {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let p = PathBuf::from(format!("/tmp/jg{nanos:x}"));
        std::fs::create_dir_all(&p).unwrap();
        PrivateTmp(p)
    }
}

impl Drop for PrivateTmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(tmp: &Path, args: &[&str]) -> (i32, Value, String) {
    let o = Command::new(BIN)
        .args(["e2e", "run", "--json", "--slow", SLOW, "--dir"])
        .arg(scenarios())
        .args(args)
        .stdin(Stdio::null())
        .env("NO_COLOR", "1")
        .env("TMPDIR", tmp)
        .output()
        .expect("spawn jonggrang");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "not JSON ({e}): {}\n{err}",
            String::from_utf8_lossy(&o.stdout)
        )
    });
    (o.status.code().unwrap_or(-1), v, err)
}

/// Pids marked as part of a sandbox under `tmp` (`E2E_SANDBOX=<tmp>/jg-e2e-…`
/// in their environment), whether or not its dir still exists.
#[cfg(target_os = "linux")]
fn marked_under(tmp: &Path) -> Vec<String> {
    let want = format!("E2E_SANDBOX={}/jg-e2e-", tmp.display());
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().parse::<u32>().is_ok())
        .filter(|e| {
            std::fs::read(e.path().join("environ")).is_ok_and(|raw| {
                raw.split(|b| *b == 0)
                    .any(|kv| kv.starts_with(want.as_bytes()))
            })
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Without /proc (macOS): `ps -E` appends each own process's environment to
/// its command line.
#[cfg(not(target_os = "linux"))]
fn marked_under(tmp: &Path) -> Vec<String> {
    let want = format!("E2E_SANDBOX={}/jg-e2e-", tmp.display());
    let out = Command::new("ps")
        .args(["-A", "-E", "-ww", "-o", "pid=,command="])
        .stdin(Stdio::null())
        .output()
        .expect("run ps");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.to_string();
            words.any(|w| w.starts_with(&want)).then_some(pid)
        })
        .collect()
}

/// `marked_under(tmp)` once it is empty, or after `EXIT_GRACE`: processes
/// teardown killed may take a moment to be reaped on a loaded machine.
fn left_after_grace(tmp: &Path) -> Vec<String> {
    let deadline = Instant::now() + EXIT_GRACE;
    loop {
        let left = marked_under(tmp);
        if left.is_empty() || Instant::now() >= deadline {
            return left;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn worker_flow_passes_headless_and_cleans_up() {
    let tmp = PrivateTmp::new();
    let (code, v, err) = run(&tmp.0, &["worker-flow"]);
    let s = &v["scenarios"][0];
    assert_eq!(s["name"], "worker-flow", "{v:#}");
    assert_eq!(s["status"], "PASS", "{v:#}\n{err}");
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["failed"], 0);
    // Every step ran.
    let steps = s["steps"].as_array().unwrap();
    assert!(
        steps.len() >= 10 && steps.iter().all(|st| st["ok"] == true),
        "{v:#}"
    );
    // Teardown left nothing: no note about it, no sandbox dir, no process.
    let notes = s["notes"].as_array().unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let dirs: Vec<_> = std::fs::read_dir(&tmp.0)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("jg-e2e-"))
        })
        .collect();
    assert!(dirs.is_empty(), "sandbox dirs left behind: {dirs:?}");
    let left = left_after_grace(&tmp.0);
    assert!(
        left.is_empty(),
        "sandbox processes still running after {EXIT_GRACE:?}: {left:?}"
    );
}

#[test]
fn an_unknown_scenario_is_an_error() {
    let o = Command::new(BIN)
        .args(["e2e", "run", "--dir"])
        .arg(scenarios())
        .arg("no-such-scenario")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("no scenario"));
}

#[test]
fn every_scenario_file_parses() {
    let o = Command::new(BIN)
        .args(["--json", "e2e", "list", "--dir"])
        .arg(scenarios())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let names: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["name"].as_str())
        .collect();
    for want in [
        "worker-flow",
        "lease-guard",
        "live-handoff",
        "remote-attach",
    ] {
        assert!(names.contains(&want), "{names:?}");
    }
}

//! The e2e runner on its first scenario, headless: `jonggrang e2e run
//! worker-flow --json` starts a real (throwaway) candi session with fake
//! harnesses and must PASS, and leave no sandbox, session or process behind.
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn scenarios() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e")
}

fn run(args: &[&str]) -> (i32, Value, String) {
    let o = Command::new(BIN)
        .args(["e2e", "run", "--json", "--dir"])
        .arg(scenarios())
        .args(args)
        .stdin(Stdio::null())
        .env("NO_COLOR", "1")
        .output()
        .expect("spawn jonggrang");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let v: Value = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}\n{err}", String::from_utf8_lossy(&o.stdout)));
    (o.status.code().unwrap_or(-1), v, err)
}

/// Pids whose environment marks them as part of the sandbox at `base`.
fn marked(base: &str) -> Vec<String> {
    let want = format!("E2E_SANDBOX={base}");
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().parse::<u32>().is_ok())
        .filter(|e| {
            std::fs::read(e.path().join("environ"))
                .is_ok_and(|raw| raw.split(|b| *b == 0).any(|kv| kv == want.as_bytes()))
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn worker_flow_passes_headless_and_cleans_up() {
    let (code, v, err) = run(&["worker-flow"]);
    let s = &v["scenarios"][0];
    assert_eq!(s["name"], "worker-flow", "{v:#}");
    assert_eq!(s["status"], "PASS", "{v:#}\n{err}");
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["failed"], 0);
    // Every step ran.
    let steps = s["steps"].as_array().unwrap();
    assert!(steps.len() >= 10 && steps.iter().all(|st| st["ok"] == true), "{v:#}");
    // Teardown left nothing: no note about it, no sandbox dir, no process.
    let notes = s["notes"].as_array().unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let left: Vec<_> = std::fs::read_dir("/tmp")
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("jg-e2e-")))
        .filter(|p| !marked(&p.display().to_string()).is_empty())
        .collect();
    assert!(left.is_empty(), "sandboxes with live processes: {left:?}");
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
    let names: Vec<&str> = v.as_array().unwrap().iter().filter_map(|s| s["name"].as_str()).collect();
    for want in ["worker-flow", "lease-guard", "live-handoff", "remote-attach"] {
        assert!(names.contains(&want), "{names:?}");
    }
}

//! `jonggrang notify` against a temp project with a controlled PATH: fake
//! OS notifiers record their arguments, no candi runs, and the global and
//! project `notify:` blocks merge field by field.
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(root: &Path, path: &str, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join(".config"))
        .env("XDG_STATE_HOME", root.join(".state"))
        .env("PATH", path)
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .env_remove("CANDI_PANE_ID")
        .env_remove("HERDR_SOCKET_PATH")
        .output()
        .expect("spawn jonggrang")
}

/// A bin dir whose notifiers append "<name> <args>" to `log`.
fn fake_bin(dir: &Path, log: &Path, names: &[&str]) {
    std::fs::create_dir_all(dir).unwrap();
    for n in names {
        let f = dir.join(n);
        std::fs::write(
            &f,
            format!(
                "#!/bin/sh\nprintf '%s %s\\n' {n} \"$*\" >> '{}'\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn wait_for(log: &Path) -> String {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(s) = std::fs::read_to_string(log) {
            if !s.is_empty() {
                return s;
            }
        }
        assert!(
            Instant::now() < end,
            "no notification logged in {}",
            log.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "not json ({e}): {}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    })
}

#[test]
fn test_sends_through_the_os_channel_and_reports_the_missing_toast() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let bin = root.join("bin");
    let log = root.join("notify.log");
    fake_bin(
        &bin,
        &log,
        &["notify-send", "osascript", "terminal-notifier"],
    );
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let o = run(root, &path, &["--json", "notify", "test"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = json(&o);
    let want = if cfg!(target_os = "macos") {
        "terminal-notifier"
    } else {
        "notify-send"
    };
    assert_eq!(v["os_channel"], want);
    let results = v["results"].as_array().unwrap();
    let os = results.iter().find(|r| r["channel"] == "os").unwrap();
    assert_eq!(os["ok"], true);
    let toast = results.iter().find(|r| r["channel"] == "toast").unwrap();
    assert_eq!(toast["ok"], false, "no candi runs in the test");

    let line = wait_for(&log);
    assert!(line.starts_with(want), "{line}");
    assert!(line.contains("gate failed: test"), "{line}");
}

#[test]
fn without_a_notifier_the_channel_is_the_terminal_escape() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let o = run(
        root,
        &empty.display().to_string(),
        &["--json", "notify", "show"],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(json(&o)["channel"], "terminal escape (OSC 777 / OSC 9)");
}

#[test]
fn show_merges_global_and_project_blocks() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let global = root.join(".config/jonggrang");
    std::fs::create_dir_all(&global).unwrap();
    std::fs::write(
        global.join("jonggrang.yaml"),
        "notify:\n  sound: false\n  events: [all_done, gate_failed]\n",
    )
    .unwrap();
    std::fs::write(root.join("jonggrang.yaml"), "notify:\n  os: false\n").unwrap();
    let o = run(root, "/usr/bin:/bin", &["--json", "notify", "show"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = json(&o);
    assert_eq!(v["enabled"], true);
    assert_eq!(v["sound"], false);
    assert_eq!(v["os"], false);
    assert_eq!(v["toast"], true);
    assert_eq!(v["events"], serde_json::json!(["all_done", "gate_failed"]));

    // Defaults: everything on.
    std::fs::remove_file(global.join("jonggrang.yaml")).unwrap();
    std::fs::remove_file(root.join("jonggrang.yaml")).unwrap();
    let v = json(&run(root, "/usr/bin:/bin", &["--json", "notify", "show"]));
    assert_eq!(v["events"].as_array().unwrap().len(), 6);
    assert_eq!(v["os"], true);
}

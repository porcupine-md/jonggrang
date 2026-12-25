//! `jonggrang doctor` against a temp project with a controlled PATH: a
//! harness the team starts must be installed (exit 1 otherwise), versions
//! are shown, and `--report` hides the home directory.
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(root: &Path, path: &str, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join(".config"))
        .env("PATH", path)
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .env_remove("CANDI_PANE_ID")
        .env_remove("HERDR_SOCKET_PATH")
        .output()
        .expect("spawn jonggrang")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn doctor_needs_the_team_harness_and_reports_without_home() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let sys = "/usr/bin:/bin";
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .unwrap()
        .success());
    let o = run(root, sys, &["up", "--no-start"]);
    assert!(o.status.success(), "{o:?}");

    // The default team's lead runs claude; it is not on this PATH.
    let o = run(root, sys, &["doctor"]);
    assert_eq!(o.status.code(), Some(1), "{}", out(&o));
    assert!(out(&o).contains("the team starts claude"), "{}", out(&o));

    // A fake claude on PATH: it is found and its version shown.
    let bin = root.join("fakebin");
    std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\necho '9.9.9 (Claude Code)'\n").unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{sys}", bin.display());
    let o = run(root, &path, &["--json", "doctor"]);
    let v: Value = serde_json::from_str(&out(&o)).unwrap();
    let find = |name: &str| {
        v["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name} in {v}"))
            .clone()
    };
    let c = find("claude");
    assert_eq!(c["level"], "ok", "{c}");
    assert!(
        c["detail"]
            .as_str()
            .unwrap()
            .starts_with("9.9.9 (Claude Code)"),
        "{c}"
    );
    assert_eq!(find("database")["level"], "ok");
    assert_eq!(
        find("candi server")["level"],
        "warn",
        "no session runs here"
    );
    assert!(find("jonggrang")["detail"]
        .as_str()
        .unwrap()
        .contains(env!("CARGO_PKG_VERSION")));
    let failed: Vec<&Value> = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["level"] == "fail")
        .collect();
    assert_eq!(v["ok"], failed.is_empty(), "{v}");
    assert_eq!(o.status.code(), Some(if failed.is_empty() { 0 } else { 1 }));

    // --report: the home directory (the temp root here) never shows.
    let o = run(root, &path, &["doctor", "--report"]);
    let r = out(&o);
    assert!(r.starts_with("```\njonggrang doctor report\n"), "{r}");
    assert!(
        r.contains("[ok] claude: 9.9.9 (Claude Code) (~/fakebin/claude)"),
        "{r}"
    );
    assert!(!r.contains(&root.display().to_string()), "{r}");
}

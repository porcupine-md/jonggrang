//! `jonggrang machine` and `jonggrang attach --remote` through the embedded
//! candi, with a private HOME (no ssh connection is made).
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_STATE_HOME", home.join(".state"))
        .env("NO_COLOR", "1")
        .env_remove("JG_ROOT")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .stdin(Stdio::null())
        .output()
        .expect("spawn jonggrang")
}

#[test]
fn remote_machine_list_and_help_go_through_the_runtime() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    let o = run(home, &["--json", "machine", "list"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v, serde_json::json!([]));

    let o = run(home, &["machine", "help"]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("jonggrang machine add <ssh-target>"), "{out}");
    assert!(!out.contains("candi machine"), "{out}");

    // `rm` is candi's `remove`: an unknown id is refused by candi itself.
    let o = run(home, &["machine", "rm", "nosuch"]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        !err.contains("Usage:\n  jonggrang machine list"),
        "rm reached remove: {err}"
    );
}

#[test]
fn remote_attach_refuses_an_option_as_target() {
    let d = tempfile::tempdir().unwrap();
    let o = run(d.path(), &["attach", "--remote=-oProxyCommand=x"]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("bad SSH target"), "{err}");
}

//! `jonggrang up` picks its project: a `$JG_ROOT` inherited from another
//! project's pane must not start that project's team from this directory.
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn up(cwd: &Path, home: &Path, jg_root: Option<&Path>, extra: &[&str]) -> Output {
    let mut c = Command::new(BIN);
    c.arg("up")
        .args(["--dry-run", "--no-files"])
        .args(extra)
        .current_dir(cwd)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("NO_COLOR", "1")
        .env_remove("JG_ROOT")
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .stdin(Stdio::null());
    if let Some(r) = jg_root {
        c.env("JG_ROOT", r);
    }
    c.output().expect("spawn jonggrang")
}

fn git_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let ok = Command::new("git")
        .args(["init", "-q"])
        .arg(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

#[test]
fn up_refuses_a_jg_root_from_another_project() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    let home = base.join("home");
    let a = base.join("a");
    let b = base.join("b");
    std::fs::create_dir_all(&home).unwrap();
    git_repo(&a);
    git_repo(&b);

    // In b's directory with a's JG_ROOT (as in one of a's agent panes).
    let o = up(&b, &home, Some(&a), &[]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "should refuse: {err}");
    assert!(err.contains(&a.display().to_string()), "{err}");
    assert!(err.contains(&b.display().to_string()), "{err}");
    assert!(err.contains("--root"), "{err}");
    // Refused before anything was set up in either project.
    assert!(!a.join(".jonggrang").exists());
    assert!(!b.join(".jonggrang").exists());

    // --root settles it.
    let o = up(&b, &home, Some(&a), &["--root", b.to_str().unwrap()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(b.join(".jonggrang").exists());

    // Matching JG_ROOT, or none: fine.
    let o = up(&a, &home, Some(&a), &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = up(&b, &home, None, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

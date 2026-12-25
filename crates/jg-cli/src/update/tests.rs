use super::*;
use std::os::unix::fs::PermissionsExt;

const ASSET: &str = "jonggrang-linux-x86_64.tar.gz";

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

/// `<root>/<dir>/{ASSET,SHA256SUMS}` with a fake binary reporting `version`.
fn release(root: &Path, dir: &str, version: &str) -> PathBuf {
    let d = root.join(dir);
    std::fs::create_dir_all(&d).unwrap();
    let stage = tempfile::tempdir().unwrap();
    let bin = stage.path().join("jonggrang");
    std::fs::write(
        &bin,
        format!("#!/bin/sh\necho 'jonggrang {version} (candi 0.1.0)'\n"),
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ok = Command::new("tar")
        .arg("-czf")
        .arg(d.join(ASSET))
        .arg("-C")
        .arg(stage.path())
        .arg("jonggrang")
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let sum = hex(&Sha256::digest(std::fs::read(d.join(ASSET)).unwrap()));
    std::fs::write(d.join("SHA256SUMS"), format!("{sum}  {ASSET}\n")).unwrap();
    d
}

/// Run the binary `update` just installed. Another test thread may fork
/// while this one's copy still had the file open for writing; that child
/// holds the write fd until it execs, and exec here fails with ETXTBSY
/// ("Text file busy") in that window. Retry briefly instead of failing.
fn run_exe(exe: &Path) -> std::process::Output {
    for _ in 0..100 {
        match Command::new(exe).output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => return r.unwrap(),
        }
    }
    panic!("{} stayed busy", exe.display())
}

struct World {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    exe: PathBuf,
}

fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("releases");
    let bin = tmp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe = bin.join("jonggrang");
    std::fs::write(&exe, "old").unwrap();
    World {
        root,
        exe,
        _tmp: tmp,
    }
}

fn ctx(w: &World, current: &str) -> Ctx {
    Ctx {
        current: v(current),
        base: format!("file://{}", w.root.display()),
        mirror: true,
        asset: ASSET.into(),
        exe: w.exe.clone(),
        releases_url: format!("file://{}", w.root.join("releases.json").display()),
        channel_file: Some(w.root.join("config/update-channel")),
    }
}

fn yes() -> UpdateArgs {
    UpdateArgs {
        yes: true,
        ..Default::default()
    }
}

#[test]
fn update_versions_compare_as_semver() {
    assert!(v("v0.30.0") < v("0.30.1"));
    assert!(v("0.30.10") > v("0.30.9"));
    assert!(v("1.0.0") > v("0.99.99"));
    assert!(v("0.31.0-rc.1") < v("0.31.0"));
    assert!(v("0.31.0-rc.1") > v("0.30.5"));
    assert_eq!(v("v0.30.0+abc"), v("0.30.0"));
    assert_eq!(v("0.30.0").tag(), "v0.30.0");
    assert!(Version::parse("0.30").is_err());
    assert!(Version::parse("latest").is_err());
}

#[test]
fn update_asset_name_per_os_and_arch() {
    assert_eq!(
        asset_name("linux", "x86_64").unwrap(),
        "jonggrang-linux-x86_64.tar.gz"
    );
    assert_eq!(
        asset_name("linux", "aarch64").unwrap(),
        "jonggrang-linux-aarch64.tar.gz"
    );
    assert_eq!(
        asset_name("macos", "x86_64").unwrap(),
        "jonggrang-macos-x86_64.tar.gz"
    );
    assert_eq!(
        asset_name("macos", "aarch64").unwrap(),
        "jonggrang-macos-arm64.tar.gz"
    );
    assert!(asset_name("windows", "x86_64").is_err());
}

#[test]
fn update_parses_sha256sums() {
    let a = "a".repeat(64);
    let b = "B".repeat(64);
    let text = format!("{a}  one.tar.gz\n{b} *two.tar.gz\n\ngarbage line\nshort  x\n");
    assert_eq!(
        parse_sums(&text),
        vec![
            (a, "one.tar.gz".to_string()),
            ("b".repeat(64), "two.tar.gz".to_string())
        ]
    );
}

#[test]
fn update_checksum_mismatch_or_missing_entry_refuses() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join(ASSET);
    std::fs::write(&f, b"payload").unwrap();
    let good = hex(&Sha256::digest(b"payload"));
    verify(&f, ASSET, &format!("{good}  {ASSET}\n")).unwrap();
    let e = verify(&f, ASSET, &format!("{}  {ASSET}\n", "0".repeat(64))).unwrap_err();
    assert!(e.to_string().contains("checksum mismatch"), "{e}");
    let e = verify(&f, ASSET, &format!("{good}  other.tar.gz\n")).unwrap_err();
    assert!(e.to_string().contains("no entry"), "{e}");
}

#[test]
fn update_replaces_a_file_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let new = tmp.path().join("new");
    let exe = tmp.path().join("jonggrang");
    std::fs::write(&new, "new").unwrap();
    std::fs::write(&exe, "old").unwrap();
    replace_exe(&new, &exe).unwrap();
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
    assert_eq!(
        std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777,
        0o755
    );
    let left: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().collect();
    assert_eq!(left.len(), 2, "no temp file left behind");
}

#[test]
fn update_check_exit_codes() {
    let w = world();
    release(&w.root, "latest/download", "0.31.0");
    let check = UpdateArgs {
        check: true,
        ..Default::default()
    };
    assert_eq!(
        run_with(&ctx(&w, "0.30.0"), &check, false).unwrap(),
        EXIT_UPDATE_AVAILABLE
    );
    assert_eq!(run_with(&ctx(&w, "0.31.0"), &check, false).unwrap(), 0);
    assert_eq!(
        run_with(&ctx(&w, "0.32.0"), &check, false).unwrap(),
        0,
        "never a downgrade"
    );
    assert_eq!(std::fs::read_to_string(&w.exe).unwrap(), "old");
}

#[test]
fn update_installs_the_latest_release() {
    let w = world();
    release(&w.root, "latest/download", "0.31.0");
    assert_eq!(run_with(&ctx(&w, "0.30.0"), &yes(), false).unwrap(), 0);
    let out = run_exe(&w.exe);
    assert!(String::from_utf8_lossy(&out.stdout).contains("jonggrang 0.31.0"));
    // Up to date now: nothing to do.
    std::fs::write(&w.exe, "old").unwrap();
    assert_eq!(run_with(&ctx(&w, "0.31.0"), &yes(), false).unwrap(), 0);
    assert_eq!(std::fs::read_to_string(&w.exe).unwrap(), "old");
}

#[test]
fn update_tampered_release_does_not_install() {
    let w = world();
    let d = release(&w.root, "latest/download", "0.31.0");
    std::fs::write(
        d.join("SHA256SUMS"),
        format!("{}  {ASSET}\n", "0".repeat(64)),
    )
    .unwrap();
    let e = run_with(&ctx(&w, "0.30.0"), &yes(), false).unwrap_err();
    assert!(format!("{e:#}").contains("checksum mismatch"), "{e:#}");
    assert_eq!(std::fs::read_to_string(&w.exe).unwrap(), "old");
}

#[test]
fn update_pinned_version_allows_a_downgrade() {
    let w = world();
    release(&w.root, "download/v0.29.0", "0.29.0");
    let args = UpdateArgs {
        version: Some("v0.29.0".into()),
        ..yes()
    };
    assert_eq!(run_with(&ctx(&w, "0.30.0"), &args, false).unwrap(), 0);
    let out = run_exe(&w.exe);
    assert!(String::from_utf8_lossy(&out.stdout).contains("0.29.0"));
    let check = UpdateArgs {
        check: true,
        ..args
    };
    assert_eq!(run_with(&ctx(&w, "0.29.0"), &check, false).unwrap(), 0);
}

#[test]
fn update_refuses_a_cargo_build_unless_forced() {
    let w = world();
    let target = w.exe.parent().unwrap().join("target");
    std::fs::create_dir_all(target.join("debug")).unwrap();
    std::fs::write(
        target.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55",
    )
    .unwrap();
    let exe = target.join("debug/jonggrang");
    std::fs::write(&exe, "old").unwrap();
    assert!(is_dev_build(&exe));
    assert!(!is_dev_build(&w.exe));
    release(&w.root, "latest/download", "0.31.0");
    let c = Ctx {
        exe: exe.clone(),
        ..ctx(&w, "0.30.0")
    };
    let e = run_with(&c, &yes(), false).unwrap_err();
    assert!(e.to_string().contains("cargo build"), "{e}");
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
    let forced = UpdateArgs {
        force: true,
        ..yes()
    };
    assert_eq!(run_with(&c, &forced, false).unwrap(), 0);
    assert_ne!(std::fs::read_to_string(&exe).unwrap(), "old");
}

#[test]
fn update_read_only_dir_suggests_the_installer() {
    if unsafe { libc::geteuid() } == 0 {
        return; // root writes anywhere
    }
    let w = world();
    let dir = w.exe.parent().unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    release(&w.root, "latest/download", "0.31.0");
    let r = run_with(&ctx(&w, "0.30.0"), &yes(), false);
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let e = r.unwrap_err().to_string();
    assert!(
        e.contains("not writable") && e.contains("JONGGRANG_INSTALL_DIR"),
        "{e}"
    );
}

#[test]
fn update_detects_a_homebrew_cellar() {
    for p in [
        "/opt/homebrew/Cellar/jonggrang/0.31.0/bin/jonggrang",
        "/usr/local/Cellar/jonggrang/0.31.0/bin/jonggrang",
        "/home/linuxbrew/.linuxbrew/Cellar/jonggrang/0.31.0/bin/jonggrang",
        "/custom/prefix/Cellar/jonggrang/0.31.0_1/bin/jonggrang",
    ] {
        assert!(is_homebrew_install(Path::new(p)), "{p}");
    }
    for p in [
        "/opt/homebrew/bin/jonggrang",
        "/home/me/.local/bin/jonggrang",
        "/opt/homebrew/Cellar/other/1.0/bin/jonggrang",
        "/home/me/Cellar-jonggrang/bin/jonggrang",
        "/home/me/cellar/jonggrang/bin/jonggrang",
    ] {
        assert!(!is_homebrew_install(Path::new(p)), "{p}");
    }
}

#[test]
fn update_leaves_a_homebrew_install_alone() {
    let w = world();
    let cellar = w.root.join("brew/Cellar/jonggrang/0.30.0/bin");
    std::fs::create_dir_all(&cellar).unwrap();
    let exe = cellar.join("jonggrang");
    std::fs::write(&exe, "old").unwrap();
    release(&w.root, "latest/download", "0.31.0");
    let c = Ctx {
        exe: exe.clone(),
        ..ctx(&w, "0.30.0")
    };
    let check = UpdateArgs {
        check: true,
        ..Default::default()
    };
    let forced = UpdateArgs {
        force: true,
        ..yes()
    };
    for args in [&check, &yes(), &forced, &UpdateArgs::default()] {
        assert_eq!(run_with(&c, args, false).unwrap(), 0);
        assert_eq!(run_with(&c, args, true).unwrap(), 0);
    }
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
}

/// A fake GitHub release list at `<root>/releases.json`.
fn release_list(root: &Path, tags: &[(&str, bool)]) {
    std::fs::create_dir_all(root).unwrap();
    let list: Vec<_> = tags
        .iter()
        .map(|(t, pre)| json!({"tag_name": t, "prerelease": pre, "draft": false}))
        .collect();
    std::fs::write(
        root.join("releases.json"),
        serde_json::to_vec(&list).unwrap(),
    )
    .unwrap();
}

#[test]
fn update_prerelease_order_is_semver() {
    assert!(v("0.32.0-rc.10") > v("0.32.0-rc.9"));
    assert!(v("0.32.0-beta.2") > v("0.32.0-alpha.9"));
    assert!(v("0.32.0-rc.1") < v("0.32.0-rc.1.1"));
    assert!(v("0.32.0-1") < v("0.32.0-rc"));
}

#[test]
fn update_newest_release_takes_prereleases_and_skips_drafts() {
    let list = br#"[
        {"tag_name": "v0.31.5", "prerelease": false, "draft": false},
        {"tag_name": "v0.32.0-rc.2", "prerelease": true, "draft": false},
        {"tag_name": "v0.33.0", "prerelease": false, "draft": true},
        {"tag_name": "nightly", "prerelease": true, "draft": false}
    ]"#;
    assert_eq!(newest_release(list).unwrap(), v("0.32.0-rc.2"));
    assert!(newest_release(b"[]").is_err());
    assert!(newest_release(b"{}").is_err());
}

#[test]
fn update_beta_channel_installs_a_prerelease_and_is_remembered() {
    let w = world();
    release(&w.root, "latest/download", "0.31.5");
    release(&w.root, "download/v0.32.0-rc.1", "0.32.0-rc.1");
    release_list(&w.root, &[("v0.31.5", false), ("v0.32.0-rc.1", true)]);
    let c = ctx(&w, "0.31.5");
    let file = c.channel_file.clone().unwrap();

    // Stable (nothing saved): 0.31.5 is the latest, nothing to do.
    assert_eq!(run_with(&c, &yes(), false).unwrap(), 0);
    assert_eq!(std::fs::read_to_string(&w.exe).unwrap(), "old");

    // --check --channel beta reports the prerelease and saves nothing.
    let check = UpdateArgs {
        check: true,
        channel: Some(Channel::Beta),
        ..Default::default()
    };
    assert_eq!(run_with(&c, &check, false).unwrap(), EXIT_UPDATE_AVAILABLE);
    assert!(!file.exists());

    // --channel beta installs it and saves the channel.
    let beta = UpdateArgs {
        channel: Some(Channel::Beta),
        ..yes()
    };
    assert_eq!(run_with(&c, &beta, false).unwrap(), 0);
    let out = run_exe(&w.exe);
    assert!(String::from_utf8_lossy(&out.stdout).contains("0.32.0-rc.1"));
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "beta");
    assert_eq!(saved_channel(Some(&file)), Channel::Beta);

    // A plain update keeps using beta: the next prerelease.
    release(&w.root, "download/v0.32.0-rc.2", "0.32.0-rc.2");
    release_list(&w.root, &[("v0.32.0-rc.2", true), ("v0.32.0-rc.1", true)]);
    assert_eq!(run_with(&ctx(&w, "0.32.0-rc.1"), &yes(), false).unwrap(), 0);
    let out = run_exe(&w.exe);
    assert!(String::from_utf8_lossy(&out.stdout).contains("0.32.0-rc.2"));

    // --channel stable switches back and saves it.
    let stable = UpdateArgs {
        channel: Some(Channel::Stable),
        ..yes()
    };
    assert_eq!(
        run_with(&ctx(&w, "0.32.0-rc.2"), &stable, false).unwrap(),
        0
    );
    assert_eq!(saved_channel(Some(&file)), Channel::Stable);
    assert_eq!(saved_channel(None), Channel::Stable);
}

#[test]
fn update_downgrade_question_says_downgrade() {
    let exe = Path::new("/x/jonggrang");
    let q = confirm_question(exe, &v("0.31.5"), &v("0.30.0"));
    assert!(
        q.starts_with("Downgrade /x/jonggrang from 0.31.5 to 0.30.0"),
        "{q}"
    );
    let q = confirm_question(exe, &v("0.30.0"), &v("0.31.5"));
    assert!(q.starts_with("Replace"), "{q}");
}

//! `machine install` against a fake host: a fake `ssh` that drops its
//! options and the target and runs the command with a fake `$HOME` and a
//! fake `uname` first on PATH. Never a real host.
use super::*;

struct Host {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    ssh: PathBuf,
}

/// Written by a child `sh`, never through a file this process opens for
/// writing: a test thread forking meanwhile would inherit that fd and make
/// running the script fail with ETXTBSY (text file busy).
fn write_exe(path: &Path, body: &str) {
    use std::io::Write;
    let mut c = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    assert!(c.wait().unwrap().success());
}

/// A fake host answering `uname -s` / `uname -m` with `s` / `m`.
fn host(s: &str, m: &str) -> Host {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let home = root.join("home");
    let bin = root.join("fakebin");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    write_exe(
        &bin.join("uname"),
        &format!("#!/bin/sh\ncase \"$1\" in -s) echo {s};; -m) echo {m};; *) echo {s};; esac\n"),
    );
    let ssh = root.join("ssh");
    write_exe(
        &ssh,
        &format!(
            "#!/bin/sh\n\
             while [ $# -gt 0 ]; do case \"$1\" in -o) shift 2;; -*) shift;; *) break;; esac; done\n\
             shift\n\
             HOME='{home}' PATH='{bin}':/usr/bin:/bin exec /bin/sh -c \"$*\"\n",
            home = home.display(),
            bin = bin.display()
        ),
    );
    Host {
        _dir: dir,
        root,
        home,
        ssh,
    }
}

/// A fake jonggrang that prints `jonggrang <v>` for `--version`.
fn fake_jonggrang(path: &Path, v: &str) {
    write_exe(
        path,
        &format!("#!/bin/sh\necho \"jonggrang {v} (candi 0.0.0)\"\n"),
    );
}

fn opts(h: &Host, current: &str, local: Platform) -> Opts {
    let exe = h.root.join("local-jonggrang");
    fake_jonggrang(&exe, current);
    Opts {
        ssh: h.ssh.clone().into(),
        local_exe: exe,
        local,
        current: Version::parse(current).unwrap(),
        base: format!("file://{}/releases", h.root.display()),
    }
}

fn linux_x86() -> Platform {
    Platform::from_uname("Linux", "x86_64").unwrap()
}

/// A release `v` for `asset` under `<root>/releases/download/v<v>/`, with a
/// SHA256SUMS; `bad_sum` writes a wrong checksum.
fn release(h: &Host, v: &str, asset: &str, bad_sum: bool) {
    let dir = h.root.join(format!("releases/download/v{v}"));
    let stage = h.root.join(format!("stage-{v}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&stage).unwrap();
    fake_jonggrang(&stage.join("jonggrang"), v);
    let tarball = dir.join(asset);
    let st = Command::new("tar")
        .arg("-czf")
        .arg(&tarball)
        .arg("-C")
        .arg(&stage)
        .arg("jonggrang")
        .status()
        .unwrap();
    assert!(st.success());
    let sum = if bad_sum {
        "0".repeat(64)
    } else {
        sha256_file(&tarball).unwrap()
    };
    std::fs::write(dir.join("SHA256SUMS"), format!("{sum}  {asset}\n")).unwrap();
}

fn installed(h: &Host) -> PathBuf {
    h.home.join(".local/bin/jonggrang")
}

#[test]
fn machine_install_copies_this_binary_then_is_idempotent() {
    let h = host("Linux", "x86_64");
    let o = opts(&h, "0.52.0", linux_x86());
    let r = install_with(&o, "me@box", None).unwrap();
    assert!(r.installed);
    assert_eq!(r.version, "0.52.0");
    assert_eq!(r.was, None);
    assert_eq!(r.source, Some("local"));
    assert_eq!(r.path, installed(&h).display().to_string());
    assert_eq!(
        std::fs::read(installed(&h)).unwrap(),
        std::fs::read(&o.local_exe).unwrap()
    );
    let j = r.json();
    assert_eq!(j["installed"], true);
    assert_eq!(j["platform"], "linux/x86_64");
    assert!(r.text().starts_with("installed jonggrang 0.52.0 on me@box"));
    // No temp file left beside it.
    let left: Vec<_> = std::fs::read_dir(h.home.join(".local/bin"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, [std::ffi::OsString::from("jonggrang")]);

    let again = install_with(&o, "me@box", None).unwrap();
    assert!(!again.installed);
    assert_eq!(again.was.as_deref(), Some("0.52.0"));
    assert_eq!(again.source, None);
    assert!(
        again.text().contains("already up to date"),
        "{}",
        again.text()
    );
    assert_eq!(again.json()["installed"], false);
}

#[test]
fn machine_install_updates_an_older_one_and_keeps_a_newer_one() {
    let h = host("Linux", "x86_64");
    std::fs::create_dir_all(h.home.join(".local/bin")).unwrap();
    fake_jonggrang(&installed(&h), "0.40.0");
    let o = opts(&h, "0.52.0", linux_x86());
    let r = install_with(&o, "box", None).unwrap();
    assert!(r.installed);
    assert_eq!(r.was.as_deref(), Some("0.40.0"));
    assert_eq!(r.version, "0.52.0");

    fake_jonggrang(&installed(&h), "0.60.0");
    let r = install_with(&o, "box", None).unwrap();
    assert!(!r.installed, "never downgrades without --version");
    assert_eq!(r.version, "0.60.0");
}

#[test]
fn machine_install_downloads_the_release_for_another_platform() {
    let h = host("Darwin", "arm64");
    release(&h, "0.52.0", "jonggrang-macos-arm64.tar.gz", false);
    let o = opts(&h, "0.52.0", linux_x86());
    let r = install_with(&o, "mac", None).unwrap();
    assert!(r.installed);
    assert_eq!(r.source, Some("release"));
    assert_eq!(r.platform.to_string(), "macos/aarch64");
    assert_eq!(r.version, "0.52.0");
}

#[test]
fn machine_install_pinned_version_comes_from_the_release() {
    let h = host("Linux", "x86_64");
    std::fs::create_dir_all(h.home.join(".local/bin")).unwrap();
    fake_jonggrang(&installed(&h), "0.60.0");
    release(&h, "0.50.1", "jonggrang-linux-x86_64.tar.gz", false);
    let o = opts(&h, "0.52.0", linux_x86());
    let r = install_with(&o, "box", Some("v0.50.1")).unwrap();
    assert!(r.installed, "--version replaces even a newer one");
    assert_eq!(r.source, Some("release"));
    assert_eq!(r.version, "0.50.1");
    assert_eq!(r.was.as_deref(), Some("0.60.0"));
    let again = install_with(&o, "box", Some("0.50.1")).unwrap();
    assert!(!again.installed);
}

#[test]
fn machine_install_refuses_a_bad_checksum() {
    let h = host("Linux", "aarch64");
    release(&h, "0.52.0", "jonggrang-linux-aarch64.tar.gz", true);
    let o = opts(&h, "0.52.0", linux_x86());
    let e = install_with(&o, "box", None).unwrap_err();
    assert!(format!("{e:#}").contains("checksum mismatch"), "{e:#}");
    assert!(!installed(&h).exists());
}

#[test]
fn machine_install_host_side_checksum_mismatch_keeps_the_old_binary() {
    let h = host("Linux", "x86_64");
    let o = opts(&h, "0.52.0", linux_x86());
    let cmd = sh_c(INSTALL_SCRIPT, &[&"0".repeat(64)]);
    let out = ssh(&o, "box", &cmd)
        .stdin(std::fs::File::open(&o.local_exe).unwrap())
        .output()
        .unwrap();
    if Command::new("sh")
        .args(["-c", "command -v sha256sum || command -v shasum"])
        .output()
        .unwrap()
        .status
        .success()
    {
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("sha256 mismatch"));
        assert!(!installed(&h).exists());
        assert_eq!(
            std::fs::read_dir(h.home.join(".local/bin"))
                .unwrap()
                .count(),
            0
        );
    }
}

#[test]
fn machine_install_refuses_bad_targets_and_unknown_platforms() {
    let h = host("FreeBSD", "amd64");
    let o = opts(&h, "0.52.0", linux_x86());
    for t in ["", "-oProxyCommand=x", "a\nb"] {
        assert!(install_with(&o, t, None).is_err(), "{t:?}");
    }
    let e = install_with(&o, "bsd", None).unwrap_err();
    assert!(format!("{e:#}").contains("no jonggrang build"), "{e:#}");
    assert!(install_with(&o, "bsd", Some("nope")).is_err());
}

#[test]
fn machine_install_reports_a_failing_ssh() {
    let h = host("Linux", "x86_64");
    let mut o = opts(&h, "0.52.0", linux_x86());
    let bad = h.root.join("bad-ssh");
    write_exe(
        &bad,
        "#!/bin/sh\necho 'ssh: connect to host box port 22: refused' >&2\nexit 255\n",
    );
    o.ssh = bad.into();
    let e = install_with(&o, "box", None).unwrap_err();
    assert!(format!("{e:#}").contains("refused"), "{e:#}");
}

#[test]
fn machine_install_parsing() {
    let p = parse_probe(
        "Linux\nx86_64\npath=/h/.local/bin/jonggrang\nversion=jonggrang 0.52.0 (candi 0.9.5)\n",
    )
    .unwrap();
    assert_eq!(p.path.as_deref(), Some("/h/.local/bin/jonggrang"));
    assert_eq!(
        version_in(p.version_line.as_deref().unwrap()),
        Some(Version::parse("0.52.0").unwrap())
    );
    let none = parse_probe("Darwin\narm64\n").unwrap();
    assert_eq!((none.path, none.version_line), (None, None));
    assert!(parse_probe("").is_err());
    assert_eq!(Platform::from_uname("Linux", "armv7l"), None);
    assert_eq!(
        Platform::from_uname("Darwin", "arm64").unwrap().to_string(),
        "macos/aarch64"
    );
    let v = |s| Version::parse(s).unwrap();
    assert!(wants_install(None, &v("1.0.0"), false));
    assert!(wants_install(Some(&v("0.9.0")), &v("1.0.0"), false));
    assert!(!wants_install(Some(&v("1.1.0")), &v("1.0.0"), false));
    assert!(wants_install(Some(&v("1.1.0")), &v("1.0.0"), true));
    assert!(!wants_install(Some(&v("1.0.0")), &v("1.0.0"), true));
    // The scripts pass the login shell as one single-quoted word.
    for s in [PROBE_SCRIPT, INSTALL_SCRIPT] {
        assert!(!s.contains('\'') && !s.contains('\\'));
    }
}

#[test]
fn machine_install_help_parses() {
    let e = InstallArgs::try_parse_from(["jonggrang machine install", "--help"]).unwrap_err();
    assert_eq!(e.exit_code(), 0);
    let a = InstallArgs::try_parse_from(["x", "me@box", "--version", "v1.2.3", "--json"]).unwrap();
    assert_eq!(
        (a.target.as_str(), a.version.as_deref(), a.json),
        ("me@box", Some("v1.2.3"), true)
    );
}

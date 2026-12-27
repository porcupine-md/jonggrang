//! Test helpers shared by the workspace crates (jg-core, jg-mcp, jg-cli unit
//! and integration tests). Not used by product code.

/// Install an executable for a test to run, from a `sh` child process.
///
/// Never write an executable in the test process and then exec it: while
/// this process holds the file open for writing, a sibling test thread may
/// fork (any `Command::spawn`), and the forked child keeps that fd until it
/// execs. Exec'ing the file in that window fails with ETXTBSY ("Text file
/// busy", os error 26). A child's fds are never inherited by this process's
/// forks, and the child has exited before we return. The file is written
/// next to `dst` and renamed over it (a new inode), as an installer does.
#[cfg(unix)]
fn install(dst: &std::path::Path, src: Option<&std::path::Path>, body: &[u8]) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut tmp = dst.as_os_str().to_owned();
    tmp.push(".installing");
    let mut child = Command::new("sh")
        .args([
            "-c",
            r#"{ if [ -n "$3" ]; then cat "$3"; else cat; fi; } > "$1" && chmod 755 "$1" && mv -f "$1" "$2""#,
            "install",
        ])
        .arg(&tmp)
        .arg(dst)
        .arg(src.map(|p| p.as_os_str()).unwrap_or_default())
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sh to install a test executable");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(body).expect("pipe the executable to sh");
    drop(stdin);
    let out = child.wait_with_output().expect("wait for sh");
    assert!(
        out.status.success(),
        "install {}: {}",
        dst.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Write `body` to `dst` as an executable (mode 755), safe to exec at once.
#[cfg(unix)]
pub fn write_executable(dst: &std::path::Path, body: impl AsRef<[u8]>) {
    install(dst, None, body.as_ref());
}

/// Copy `src` to `dst` as an executable (mode 755), safe to exec at once.
#[cfg(unix)]
pub fn copy_executable(src: &std::path::Path, dst: &std::path::Path) {
    install(dst, Some(src), &[]);
}

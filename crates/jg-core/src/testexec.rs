//! Installing executables that are exec'd right away, without ETXTBSY.
//! Used by tests across the workspace (jg-core, jg-mcp, jg-cli, jg-tunnel,
//! jonggrang-sdk) and by the e2e sandbox (`try_write_executable`).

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
fn install(
    dst: &std::path::Path,
    src: Option<&std::path::Path>,
    body: &[u8],
) -> std::io::Result<()> {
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
        .spawn()?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let wrote = stdin.write_all(body);
    drop(stdin);
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(std::io::Error::other(format!(
            "install {}: {}",
            dst.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    wrote
}

/// Write `body` to `dst` as an executable (mode 755), safe to exec at once;
/// the fallible form of [`write_executable`], for product code.
#[cfg(unix)]
pub fn try_write_executable(dst: &std::path::Path, body: impl AsRef<[u8]>) -> std::io::Result<()> {
    install(dst, None, body.as_ref())
}

/// Write `body` to `dst` as an executable (mode 755), safe to exec at once.
#[cfg(unix)]
pub fn write_executable(dst: &std::path::Path, body: impl AsRef<[u8]>) {
    install(dst, None, body.as_ref()).unwrap_or_else(|e| panic!("install a test executable: {e}"));
}

/// Copy `src` to `dst` as an executable (mode 755), safe to exec at once.
#[cfg(unix)]
pub fn copy_executable(src: &std::path::Path, dst: &std::path::Path) {
    install(dst, Some(src), &[]).unwrap_or_else(|e| panic!("install a test executable: {e}"));
}

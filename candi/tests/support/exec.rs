//! Installs test executables without ETXTBSY. Never write a script in the
//! test process and then exec it: a sibling test thread's fork inherits the
//! open write fd until it execs, and exec'ing the file in that window fails
//! with "Text file busy" (os error 26). The file is written by a `sh` child
//! (whose fds nobody here inherits) next to `dst` and renamed over it. The
//! same helper as `crate::test_support::write_executable` in the library.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Writes `body` to `dst` with `mode` (e.g. 0o755), safe to exec at once.
pub fn write_executable(dst: &Path, body: impl AsRef<[u8]>, mode: u32) {
    let mut tmp = dst.as_os_str().to_owned();
    tmp.push(".installing");
    let mut child = Command::new("sh")
        .args([
            "-c",
            r#"cat > "$1" && chmod "$3" "$1" && mv -f "$1" "$2""#,
            "install",
        ])
        .arg(&tmp)
        .arg(dst)
        .arg(format!("{mode:o}"))
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sh to install a test executable");
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(body.as_ref())
        .expect("pipe the executable to sh");
    drop(stdin);
    let out = child.wait_with_output().expect("wait for sh");
    assert!(
        out.status.success(),
        "install {}: {}",
        dst.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

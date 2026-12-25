//! Helpers shared by the jg-cli integration tests (`mod common;`).
#![allow(dead_code)]

/// A fresh temp dir with a short path, removed on drop. Use it for any test
/// world that binds a Unix socket (a fake candi's `candi.sock`): a socket
/// path must fit in `sun_path` (104 bytes on macOS, 108 on Linux), and
/// `$TMPDIR` can be long (macOS: `/var/folders/xx/…/T/`).
pub fn short_tempdir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("jg")
        .tempdir_in("/tmp")
        .expect("create a short temp dir under /tmp")
}

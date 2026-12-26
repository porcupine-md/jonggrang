//! Stamp the git commit this binary is built from into `JG_BUILD_COMMIT`
//! (full hash, empty outside a git checkout, e.g. a source tarball) and
//! `JG_BUILD_DIRTY` (`1` when tracked files differed from that commit).
//! `jg_mcp::build_commit()` reads them; `jonggrang --version` shows them and
//! a stale MCP server compares them (see src/stale.rs).
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    // Rerun when HEAD moves (commit, checkout, reset: logs/HEAD) or the
    // index changes. Edits to files alone do not rerun this script, so the
    // dirty flag is as of the last such change.
    for p in ["HEAD", "logs/HEAD", "index"] {
        if let Some(gp) = git(
            &dir,
            &["rev-parse", "--path-format=absolute", "--git-path", p],
        ) {
            if Path::new(&gp).exists() {
                println!("cargo:rerun-if-changed={gp}");
            }
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
    let commit = git(&dir, &["rev-parse", "HEAD"]).unwrap_or_default();
    let dirty = !commit.is_empty()
        && git(&dir, &["status", "--porcelain", "--untracked-files=no"])
            .is_some_and(|s| !s.is_empty());
    println!("cargo:rustc-env=JG_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=JG_BUILD_DIRTY={}", u8::from(dirty));
}

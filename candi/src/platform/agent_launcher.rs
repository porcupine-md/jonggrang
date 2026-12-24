//! The line `agent.start` types into a pane's shell.
//!
//! A short launch command is typed as is. A long one (an env scrub plus a
//! harness's prompt and flags easily passes 1 KiB) would hit the tty's
//! canonical-mode line limit: `MAX_CANON` is 1024 bytes on Darwin, so the
//! kernel refuses the line there. So past [`MAX_INLINE_LAUNCH_BYTES`] the
//! exact same argv goes into a private, owner-only launcher script and the
//! shell gets a short `sh '<script>'` line instead. The script deletes itself
//! and then `exec`s the command, so the pane's foreground job becomes the
//! agent just as with the inline line (the env scrub already runs as
//! `sh -c … exec "$@"`).

use std::path::{Path, PathBuf};

/// Longest launch command typed inline. Half of Darwin's 1024-byte
/// `MAX_CANON`, leaving room for the shell's own line editing and encoding.
pub(crate) const MAX_INLINE_LAUNCH_BYTES: usize = 512;

/// What to type, and the launcher script it runs (if any), so a failed
/// submission can remove it.
#[derive(Debug)]
pub(crate) struct LaunchLine {
    pub(crate) command: String,
    pub(crate) script: Option<PathBuf>,
}

impl LaunchLine {
    /// Remove the launcher script after a failed submission.
    pub(crate) fn discard(&self) {
        if let Some(path) = &self.script {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The line to type for `argv` in shell `shell_name`: inline when short,
/// else a launcher script in the per-user launcher directory. `Ok(None)`:
/// the argv cannot be encoded for this shell.
pub(crate) fn launch_line(
    argv: &[String],
    shell_name: &str,
) -> std::io::Result<Option<LaunchLine>> {
    launch_line_in(&launcher_dir(), argv, shell_name, MAX_INLINE_LAUNCH_BYTES)
}

pub(crate) fn launch_line_in(
    dir: &Path,
    argv: &[String],
    shell_name: &str,
    max_inline: usize,
) -> std::io::Result<Option<LaunchLine>> {
    let Some(command) = super::interactive_shell_command(argv, shell_name) else {
        return Ok(None);
    };
    if command.len() <= max_inline {
        return Ok(Some(LaunchLine {
            command,
            script: None,
        }));
    }
    #[cfg(unix)]
    {
        let script = unix::write_launcher(dir, argv)?;
        let line = ["sh".to_string(), script.display().to_string()];
        match super::interactive_shell_command(&line, shell_name) {
            Some(command) => Ok(Some(LaunchLine {
                command,
                script: Some(script),
            })),
            None => {
                let _ = std::fs::remove_file(&script);
                Ok(None)
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(Some(LaunchLine {
            command,
            script: None,
        }))
    }
}

/// `<temp>/candi-launch-<uid>`: private to the user (0700), outside any
/// project tree.
fn launcher_dir() -> PathBuf {
    #[cfg(unix)]
    let name = format!("candi-launch-{}", unsafe { libc::geteuid() });
    #[cfg(not(unix))]
    let name = "candi-launch".to_string();
    std::env::temp_dir().join(name)
}

/// POSIX single-quoting, safe for any bytes including newlines.
pub(crate) fn posix_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// The launcher script for `argv`: delete itself, then exec the command.
pub(crate) fn script_body(argv: &[String]) -> String {
    let command = argv
        .iter()
        .map(|arg| posix_quote(arg))
        .collect::<Vec<_>>()
        .join(" ");
    format!("#!/bin/sh\nrm -f -- \"$0\"\nexec {command}\n")
}

#[cfg(unix)]
mod unix {
    use std::fs;
    use std::io::{self, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    /// Launcher scripts a shell never ran (pane closed first) are removed
    /// after this long.
    const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

    /// Create `dir` 0700 if missing; refuse it unless it is a real directory
    /// owned by us that nobody else can enter.
    fn ensure_private_dir(dir: &Path) -> io::Result<()> {
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        let meta = fs::symlink_metadata(dir)?;
        let uid = unsafe { libc::geteuid() };
        if !meta.file_type().is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "launcher directory {} is not a private directory of this user",
                    dir.display()
                ),
            ));
        }
        Ok(())
    }

    fn sweep_stale(dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !(name.starts_with("launch-") && name.ends_with(".sh")) {
                continue;
            }
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age > STALE_AFTER);
            if old {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn random_name() -> String {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut h = RandomState::new().build_hasher();
        h.write_u32(std::process::id());
        h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        if let Ok(t) = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH) {
            h.write_u128(t.as_nanos());
        }
        let a = h.finish();
        let mut h2 = RandomState::new().build_hasher();
        h2.write_u64(a);
        format!("launch-{a:016x}{:016x}.sh", h2.finish())
    }

    pub(super) fn write_launcher(dir: &Path, argv: &[String]) -> io::Result<PathBuf> {
        ensure_private_dir(dir)?;
        sweep_stale(dir);
        let body = super::script_body(argv);
        for _ in 0..16 {
            let path = dir.join(random_name());
            let file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o700)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&path);
            let mut file = match file {
                Ok(file) => file,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            };
            if let Err(err) = file.write_all(body.as_bytes()) {
                let _ = fs::remove_file(&path);
                return Err(err);
            }
            return Ok(path);
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not pick a free launcher script name",
        ))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);
    impl TempDir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn tempdir() -> TempDir {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "candi-launcher-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        TempDir(dir)
    }

    fn args(n: usize) -> Vec<String> {
        let mut v = vec!["pi".to_string(), "--approve".into()];
        v.push("--append-system-prompt".into());
        v.push("x".repeat(n));
        v
    }

    #[test]
    fn short_line_stays_inline() {
        let dir = tempdir();
        let line = launch_line_in(dir.path(), &args(20), "bash", MAX_INLINE_LAUNCH_BYTES)
            .unwrap()
            .unwrap();
        assert!(line.script.is_none());
        assert!(line.command.starts_with("pi --approve"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn long_line_takes_a_private_launcher() {
        let base = tempdir();
        let dir = base.path().join("launch");
        let argv = args(2000);
        let line = launch_line_in(&dir, &argv, "zsh", MAX_INLINE_LAUNCH_BYTES)
            .unwrap()
            .unwrap();
        let script = line.script.clone().unwrap();
        assert!(line.command.len() < 200, "{}", line.command);
        assert!(line.command.starts_with("sh "), "{}", line.command);
        assert!(line.command.contains(&*script.display().to_string()));
        assert!(script.starts_with(&dir));
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        let file_mode = std::fs::metadata(&script).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o700);
        assert_eq!(
            std::fs::read_to_string(&script).unwrap(),
            script_body(&argv)
        );
        line.discard();
        assert!(!script.exists());
    }

    #[test]
    fn script_quotes_every_argument() {
        let argv: Vec<String> = ["sh", "-c", "a b", "it's", "$HOME", "x\ny", "\"q\"", ""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let body = script_body(&argv);
        assert_eq!(
            body,
            "#!/bin/sh\nrm -f -- \"$0\"\nexec 'sh' '-c' 'a b' 'it'\\''s' '$HOME' 'x\ny' '\"q\"' ''\n"
        );
    }

    #[test]
    fn script_runs_the_exact_argv_and_removes_itself() {
        let base = tempdir();
        let dir = base.path().join("launch");
        let weird = ["a b", "it's", "$HOME", "x\ny", "\"q\"", "", "`id`"];
        let mut argv = vec![
            "sh".to_string(),
            "-c".into(),
            "for a; do printf '<%s>' \"$a\"; done".into(),
            "sh".into(),
        ];
        argv.extend(weird.iter().map(|s| s.to_string()));
        argv.push("y".repeat(1500));
        let line = launch_line_in(&dir, &argv, "bash", MAX_INLINE_LAUNCH_BYTES)
            .unwrap()
            .unwrap();
        let script = line.script.clone().unwrap();
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(&line.command)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let mut want: String = weird.iter().map(|w| format!("<{w}>")).collect();
        want.push_str(&format!("<{}>", "y".repeat(1500)));
        assert_eq!(String::from_utf8(out.stdout).unwrap(), want);
        assert!(!script.exists(), "launcher must delete itself");
    }

    #[test]
    fn refuses_a_shared_directory() {
        let base = tempdir();
        let dir = base.path().join("open");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        let err = launch_line_in(&dir, &args(2000), "bash", MAX_INLINE_LAUNCH_BYTES).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }
}

//! One scenario's isolated world: a temp git repository, its own candi
//! session `jg-e2e-<rand>`, isolated XDG config/state dirs for jonggrang and
//! candi (HOME is kept, so a real harness keeps its login), a `bin/` first
//! on PATH with the binary under test and fake harnesses, and a records
//! directory. [`Sandbox::teardown`] stops the session, kills every process
//! started inside the sandbox and removes the temp dirs.
use anyhow::{bail, Context};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Variable every sandbox process carries: how teardown finds strays.
pub const MARK: &str = "E2E_SANDBOX";

pub struct Sandbox {
    pub base: PathBuf,
    pub root: PathBuf,
    pub records: PathBuf,
    pub bin_dir: PathBuf,
    pub session: String,
    /// The binary under test.
    pub exe: PathBuf,
    /// Environment set on every command (on top of the scrubbed parent env).
    pub env: BTreeMap<String, String>,
    /// Variables removed from every command's environment.
    pub remove: Vec<String>,
    pub spawned: Vec<(Child, PathBuf)>,
    /// `${NAME}` values saved by steps.
    pub vars: BTreeMap<String, String>,
    /// Timeouts are multiplied by this (10 with a real harness).
    pub scale: u64,
}

/// 8 hex digits from /dev/urandom (time and pid as a fallback).
pub fn rand_hex() -> String {
    use std::io::Read;
    let mut b = [0u8; 4];
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok();
    if !ok {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        b = ((t as u32) ^ std::process::id()).to_le_bytes();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A short temp base: candi's socket lives at
/// `<base>/config/candi/sessions/<session>/candi.sock`, and a Unix socket
/// path must stay under ~107 bytes.
fn temp_base() -> PathBuf {
    let t = std::env::temp_dir();
    if t.as_os_str().len() <= 40 {
        t
    } else {
        PathBuf::from("/tmp")
    }
}

/// Is this variable one a sandbox must not inherit (it would point a
/// command at the user's own team, session or pane)?
pub fn scrubbed(name: &str) -> bool {
    // The runner's own settings (JG_E2E_BIN, JG_E2E_REMOTE) pass through.
    (name.starts_with("JG_") && !name.starts_with("JG_E2E_"))
        || name.starts_with("CANDI_")
        || name.starts_with("HERDR_")
        || name.starts_with("E2E_")
        || name == "XDG_CONFIG_HOME"
        || name == "XDG_STATE_HOME"
}

impl Sandbox {
    /// `fakes`: harness kinds that get a fake binary on PATH.
    pub fn create(
        exe: &Path,
        fakes: &[&str],
        files: &BTreeMap<String, String>,
    ) -> anyhow::Result<Sandbox> {
        let id = rand_hex();
        let base = temp_base().join(format!("jg-e2e-{id}"));
        std::fs::create_dir_all(&base).with_context(|| format!("create {}", base.display()))?;
        let base = std::fs::canonicalize(&base)?;
        let root = base.join("repo");
        let records = base.join("records");
        let bin_dir = base.join("bin");
        for d in [
            &root,
            &records,
            &bin_dir,
            &base.join("config"),
            &base.join("state"),
        ] {
            std::fs::create_dir_all(d)?;
        }
        // A debug build of candi keeps its sessions under `candi-dev`, while
        // jg-runtime always looks under `candi` (a known mismatch: a debug
        // `up` cannot find the server it started). One directory for both.
        for d in ["config", "state"] {
            let real = base.join(d).join("candi-dev");
            std::fs::create_dir_all(&real)?;
            std::os::unix::fs::symlink(&real, base.join(d).join("candi"))?;
        }
        let session = format!("jg-e2e-{id}");
        let mut env = BTreeMap::new();
        let path = std::env::var("PATH").unwrap_or_default();
        let s = |p: &Path| p.display().to_string();
        env.insert("PATH".into(), format!("{}:{path}", s(&bin_dir)));
        env.insert("XDG_CONFIG_HOME".into(), s(&base.join("config")));
        env.insert("XDG_STATE_HOME".into(), s(&base.join("state")));
        env.insert("CANDI_SESSION".into(), session.clone());
        env.insert("JG_ROOT".into(), s(&root));
        env.insert("NO_COLOR".into(), "1".into());
        env.insert("GIT_CONFIG_GLOBAL".into(), "/dev/null".into());
        env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
        env.insert(MARK.into(), s(&base));
        env.insert("E2E_ROOT".into(), s(&root));
        env.insert("E2E_RECORDS".into(), s(&records));
        env.insert("E2E_SESSION".into(), session.clone());
        env.insert("E2E_BIN".into(), s(exe));
        env.insert("E2E_ID".into(), id.clone());
        env.insert("E2E_REAL_PATH".into(), path);
        let remove = std::env::vars_os()
            .filter_map(|(k, _)| k.into_string().ok())
            .filter(|k| scrubbed(k) && !env.contains_key(k))
            .collect();
        let sb = Sandbox {
            base,
            root,
            records,
            bin_dir,
            session,
            exe: exe.to_path_buf(),
            env,
            remove,
            spawned: Vec::new(),
            vars: BTreeMap::new(),
            scale: 1,
        };
        sb.install_bin(fakes)?;
        sb.init_repo(files)?;
        Ok(sb)
    }

    fn install_bin(&self, fakes: &[&str]) -> anyhow::Result<()> {
        let q = crate::files::sh_quote(&self.exe.display().to_string());
        // Written from a sh child: an fd opened for writing here could leak
        // into a concurrent fork and make exec fail with ETXTBSY.
        let write = |name: &str, body: &str| -> anyhow::Result<()> {
            jg_core::testexec::try_write_executable(&self.bin_dir.join(name), body)?;
            Ok(())
        };
        write("jonggrang", &format!("#!/bin/sh\nexec {q} \"$@\"\n"))?;
        for kind in fakes {
            write(
                kind,
                &format!("#!/bin/sh\nexec {q} e2e fake-agent --kind {kind} -- \"$@\"\n"),
            )?;
        }
        // Passes through to the real ssh; with $E2E_REMOTE_PREFIX it puts that
        // shell text in front of every remote command (see `ssh-wrap`).
        write(
            "ssh",
            &format!("#!/bin/sh\nexec {q} e2e ssh-wrap -- \"$@\"\n"),
        )?;
        Ok(())
    }

    fn init_repo(&self, files: &BTreeMap<String, String>) -> anyhow::Result<()> {
        let git = |args: &[&str]| -> anyhow::Result<()> {
            let o = self.command("git").args(args).output()?;
            if !o.status.success() {
                bail!(
                    "git {}: {}",
                    args.join(" "),
                    String::from_utf8_lossy(&o.stderr)
                );
            }
            Ok(())
        };
        git(&["init", "-q", "-b", "main"])?;
        git(&["config", "user.email", "e2e@jonggrang.invalid"])?;
        git(&["config", "user.name", "jonggrang e2e"])?;
        git(&["config", "commit.gpgsign", "false"])?;
        let mut files = files.clone();
        files
            .entry("README.md".into())
            .or_insert_with(|| "# e2e sandbox\n".into());
        for (rel, text) in &files {
            if rel.starts_with('/') || rel.split('/').any(|c| c == "..") {
                bail!("file {rel:?} must stay inside the repository");
            }
            let p = self.root.join(rel);
            if let Some(d) = p.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(&p, text)?;
        }
        git(&["add", "-A"])?;
        git(&["commit", "-qm", "e2e: initial"])?;
        Ok(())
    }

    /// A command with the sandbox environment, run in the repository.
    pub fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.current_dir(&self.root);
        for k in &self.remove {
            c.env_remove(k);
        }
        c.envs(&self.env);
        c.envs(&self.vars);
        c
    }

    /// `sh -c script` in the sandbox, in its own process group.
    pub fn sh(&self, script: &str) -> Command {
        let mut c = self.command("sh");
        c.arg("-c").arg(script);
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        c
    }

    /// Start `script` in the background; its output goes to a log file.
    pub fn spawn(
        &mut self,
        script: &str,
        extra: &BTreeMap<String, String>,
    ) -> anyhow::Result<PathBuf> {
        let log = self
            .records
            .join(format!("spawn-{}.log", self.spawned.len() + 1));
        let f = std::fs::File::create(&log)?;
        let child = self
            .sh(script)
            .envs(extra)
            .stdin(Stdio::null())
            .stdout(f.try_clone()?)
            .stderr(f)
            .spawn()
            .context("spawn")?;
        self.spawned.push((child, log.clone()));
        Ok(log)
    }

    /// `${NAME}` -> value, for the sandbox's variables and saved ones.
    pub fn expand(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (k, v) in self.env.iter().chain(&self.vars) {
            out = out.replace(&format!("${{{k}}}"), v);
        }
        out
    }

    /// Stop the session, kill every process of the sandbox, remove it
    /// (unless `keep`). Never fails: a step it cannot do is reported.
    pub fn teardown(&mut self, keep: bool) -> Vec<String> {
        let mut notes = Vec::new();
        // Ask the session's server to stop (it closes its panes).
        let sock = self
            .base
            .join("config/candi/sessions")
            .join(&self.session)
            .join("candi.sock");
        let stopped = if std::os::unix::net::UnixStream::connect(&sock).is_err() {
            Ok(Some(true))
        } else {
            self.command(&self.exe.display().to_string())
                .args(["runtime", "session", "stop", &self.session])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(|c| wait_timeout(c, Duration::from_secs(10)))
        };
        if let Ok(Some(false)) | Err(_) = stopped {
            notes.push(format!("session {} did not stop cleanly", self.session));
        }
        // Background steps (and their process groups).
        for (child, _) in &mut self.spawned {
            kill_group(child.id(), libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        for (child, _) in &mut self.spawned {
            while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(20));
            }
            kill_group(child.id(), libc::SIGKILL);
            let _ = child.wait();
        }
        // Then everything that still carries the sandbox mark.
        for sig in [libc::SIGTERM, libc::SIGKILL] {
            let left = marked_processes(&self.base);
            for pid in &left {
                // SAFETY: plain kill(2) on a pid carrying the sandbox mark.
                unsafe {
                    libc::kill(*pid, sig);
                }
            }
            if left.is_empty() {
                break;
            }
            // After SIGKILL only the exit is left, but a loaded machine can
            // take seconds to schedule it: wait longer (still bounded).
            let grace = if sig == libc::SIGKILL { 5000 } else { 1500 };
            let deadline = Instant::now() + Duration::from_millis(grace);
            while Instant::now() < deadline && !marked_processes(&self.base).is_empty() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let left = marked_processes(&self.base);
        if !left.is_empty() {
            notes.push(format!("processes still running after teardown: {left:?}"));
        }
        if keep {
            notes.push(format!("kept {}", self.base.display()));
        } else if let Err(e) = std::fs::remove_dir_all(&self.base) {
            notes.push(format!("remove {}: {e}", self.base.display()));
        }
        notes
    }
}

fn kill_group(pid: u32, sig: i32) {
    // SAFETY: kill(2) on the process group we created with process_group(0).
    unsafe {
        libc::kill(-(pid as i32), sig);
    }
}

/// Wait for `child` up to `t`; kill it after. `Some(success)` when it
/// exited in time.
fn wait_timeout(mut child: Child, t: Duration) -> Option<bool> {
    let deadline = Instant::now() + t;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Some(st.success()),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Pids (other than this process) whose environment has `E2E_SANDBOX=<base>`.
pub fn marked_processes(base: &Path) -> Vec<i32> {
    let want = format!("{MARK}={}", base.display()).into_bytes();
    let me = std::process::id() as i32;
    pids_with_env(|kv| kv == want.as_slice())
        .into_iter()
        .filter(|pid| *pid != me)
        .collect()
}

/// Pids with an environment entry (`K=V`) for which `hit` holds: from
/// `/proc/<pid>/environ` on Linux.
#[cfg(target_os = "linux")]
fn pids_with_env(hit: impl Fn(&[u8]) -> bool) -> Vec<i32> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    dir.filter_map(|e| e.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|raw| raw.split(|b| *b == 0).any(&hit))
        })
        .collect()
}

/// Without /proc (macOS): `ps -E` appends each own process's environment
/// to its command line; entries are matched word by word (sandbox paths
/// have no spaces).
#[cfg(not(target_os = "linux"))]
fn pids_with_env(hit: impl Fn(&[u8]) -> bool) -> Vec<i32> {
    std::process::Command::new("ps")
        .args(["-A", "-E", "-ww", "-o", "pid=,command="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map(|o| ps_env_pids(&String::from_utf8_lossy(&o.stdout), hit))
        .unwrap_or_default()
}

/// Parse `ps -o pid=,command=` lines (environment appended) into the pids
/// with a word for which `hit` holds.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn ps_env_pids(out: &str, hit: impl Fn(&[u8]) -> bool) -> Vec<i32> {
    out.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.parse::<i32>().ok()?;
            words.any(|w| hit(w.as_bytes())).then_some(pid)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_what_would_reach_the_users_team() {
        for k in [
            "JG_AGENT",
            "JG_ROOT",
            "CANDI_SOCKET_PATH",
            "CANDI_PANE_ID",
            "HERDR_ENV",
            "XDG_CONFIG_HOME",
        ] {
            assert!(scrubbed(k), "{k}");
        }
        for k in ["HOME", "PATH", "TERM", "SSH_AUTH_SOCK", "JG_E2E_REMOTE"] {
            assert!(!scrubbed(k), "{k}");
        }
    }

    #[test]
    fn ps_output_with_environment_finds_marked_pids() {
        let out = "  101 /bin/zsh -l HOME=/u E2E_SANDBOX=/tmp/jg-e2e-ab PATH=/bin\n  \
                   102 jonggrang runtime server E2E_SANDBOX=/tmp/jg-e2e-other\n  \
                   103 /usr/sbin/syslogd\n";
        let hit = |w: &[u8]| w == b"E2E_SANDBOX=/tmp/jg-e2e-ab";
        assert_eq!(ps_env_pids(out, hit), vec![101]);
    }

    #[test]
    fn rand_hex_is_eight_hex_digits() {
        let a = rand_hex();
        assert_eq!(a.len(), 8);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(jg_runtime::valid_session_name(&format!("jg-e2e-{a}")));
    }
}

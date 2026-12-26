//! `jonggrang.exec` / `jonggrang.exec.result`: the server runs allowlisted
//! jonggrang commands for its clients (see `api::schema::jonggrang`).
//!
//! A job runs on its own thread; the request answers at once with a job id and
//! the client polls. Jobs live in a process-wide table: finished jobs are
//! removed when polled, or after `UNCLAIMED_TTL` when nobody polls them.
//! While a job runs, a poll returns the tail of its output so far
//! (`progress`), so a client can show a long command (`up`) working.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::api::schema::{
    jonggrang_exec_allowed, JonggrangExecOutcome, JonggrangExecParams, JonggrangExecResultParams,
    JonggrangRootEntry, JonggrangRootParams, ResponseResult, JONGGRANG_ROOT_MAX_CWDS,
};
use crate::app::App;

use super::responses::{encode_error, encode_success};

/// Jobs running at once; more are refused with `jonggrang_busy`.
const MAX_RUNNING_JOBS: usize = 16;
/// A finished job nobody polled is dropped after this.
const UNCLAIMED_TTL: Duration = Duration::from_secs(600);
/// stdout is returned whole up to this size (the ledger query is JSON), then tailed.
const STDOUT_MAX_BYTES: usize = 256 * 1024;
const STDERR_MAX_BYTES: usize = 16 * 1024;
/// The live output tail (stdout and stderr interleaved) a running job keeps.
const PROGRESS_MAX_BYTES: usize = 8 * 1024;

/// jonggrang identity variables of the server process: they would point the
/// command at whatever agent or project launched the server.
const SCRUBBED_VARS: [&str; 4] = ["JG_ROOT", "JG_AGENT", "JG_ROLE", "JG_KIND"];

#[derive(Default)]
struct Jobs {
    next: u64,
    /// Running jobs and the tail of their output so far.
    running: HashMap<String, Progress>,
    finished: HashMap<String, (Instant, JonggrangExecOutcome)>,
}

/// The bounded output tail of a running job, shared with its reader threads.
type Progress = Arc<Mutex<Vec<u8>>>;

static JOBS: LazyLock<Mutex<Jobs>> = LazyLock::new(Mutex::default);

type ExecError = (&'static str, String);

fn lock_jobs() -> std::sync::MutexGuard<'static, Jobs> {
    JOBS.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The jonggrang executable this server runs inside.
fn jonggrang_exe() -> Result<PathBuf, ExecError> {
    let exe = std::env::current_exe().map_err(|err| {
        (
            "jonggrang_unavailable",
            format!("cannot locate the jonggrang binary: {err}"),
        )
    })?;
    let is_jonggrang = exe
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("jonggrang"));
    if !is_jonggrang {
        return Err((
            "jonggrang_unavailable",
            "this server does not run inside the jonggrang binary".to_owned(),
        ));
    }
    Ok(exe)
}

/// Validate and start a job; returns its id.
pub(crate) fn start_job(params: &JonggrangExecParams) -> Result<String, ExecError> {
    validate(params)?;
    start_job_with(jonggrang_exe()?, params)
}

fn validate(params: &JonggrangExecParams) -> Result<(), ExecError> {
    if !jonggrang_exec_allowed(&params.args) {
        return Err((
            "invalid_request",
            format!(
                "jonggrang.exec does not run `jonggrang {}`",
                params.args.join(" ")
            ),
        ));
    }
    let root = Path::new(&params.root);
    if !root.is_absolute() || !root.is_dir() {
        return Err((
            "invalid_request",
            format!("{} is not a directory on the server", params.root),
        ));
    }
    Ok(())
}

fn start_job_with(exe: PathBuf, params: &JonggrangExecParams) -> Result<String, ExecError> {
    let job = {
        let mut jobs = lock_jobs();
        let now = Instant::now();
        jobs.finished.retain(|_, (finished_at, _)| {
            now.saturating_duration_since(*finished_at) < UNCLAIMED_TTL
        });
        if jobs.running.len() >= MAX_RUNNING_JOBS {
            return Err((
                "jonggrang_busy",
                "too many jonggrang commands are running; retry shortly".to_owned(),
            ));
        }
        jobs.next = jobs.next.wrapping_add(1);
        let job = format!("jg-{}-{}", std::process::id(), jobs.next);
        let progress = Progress::default();
        jobs.running.insert(job.clone(), progress.clone());
        (job, progress)
    };
    let (job, progress) = job;
    let root = params.root.clone();
    let args = params.args.clone();
    let thread_job = job.clone();
    let spawned = std::thread::Builder::new()
        .name("jonggrang-exec".into())
        .spawn(move || {
            let outcome = run(&exe, &root, &args, &progress);
            let mut jobs = lock_jobs();
            jobs.running.remove(&thread_job);
            jobs.finished.insert(thread_job, (Instant::now(), outcome));
        });
    if let Err(err) = spawned {
        lock_jobs().running.remove(&job);
        return Err((
            "jonggrang_unavailable",
            format!("could not start jonggrang: {err}"),
        ));
    }
    Ok(job)
}

fn run(exe: &Path, root: &str, args: &[String], progress: &Progress) -> JonggrangExecOutcome {
    let mut command = std::process::Command::new(exe);
    command
        .arg("--root")
        .arg(root)
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for name in SCRUBBED_VARS {
        command.env_remove(name);
    }
    let failed = |err: std::io::Error| JonggrangExecOutcome {
        success: false,
        exit_code: None,
        stdout: String::new(),
        stderr: format!("run jonggrang: {err}"),
    };
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => return failed(err),
    };
    let stdout = child
        .stdout
        .take()
        .map(|pipe| read_tracked(pipe, STDOUT_MAX_BYTES, progress.clone()));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| read_tracked(pipe, STDERR_MAX_BYTES, progress.clone()));
    let status = child.wait();
    let collect = |reader: Option<std::thread::JoinHandle<Vec<u8>>>| {
        reader
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default()
    };
    let (stdout, stderr) = (collect(stdout), collect(stderr));
    match status {
        Ok(status) => JonggrangExecOutcome {
            success: status.success(),
            exit_code: status.code(),
            stdout: tail(&stdout, STDOUT_MAX_BYTES),
            stderr: tail(&stderr, STDERR_MAX_BYTES),
        },
        Err(err) => failed(err),
    }
}

/// Read `pipe` to its end on a thread: keep its end (at least `max` bytes,
/// cut by [`tail`] later) and append every chunk to `progress`, bounded to
/// about [`PROGRESS_MAX_BYTES`].
fn read_tracked(
    mut pipe: impl Read + Send + 'static,
    max: usize,
    progress: Progress,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let read = match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            kept.extend_from_slice(&chunk[..read]);
            if kept.len() > max * 2 {
                kept.drain(..kept.len() - max);
            }
            let mut shared = progress
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            shared.extend_from_slice(&chunk[..read]);
            if shared.len() > PROGRESS_MAX_BYTES * 2 {
                let excess = shared.len() - PROGRESS_MAX_BYTES;
                shared.drain(..excess);
            }
        }
        kept
    })
}

/// The last `max` bytes of `bytes` as text, cut at a line start when possible.
fn tail(bytes: &[u8], max: usize) -> String {
    if bytes.len() <= max {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let cut = &bytes[bytes.len() - max..];
    let cut = cut
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(cut, |newline| &cut[newline + 1..]);
    String::from_utf8_lossy(cut).into_owned()
}

/// How a polled job stands.
#[derive(Debug)]
pub(crate) enum JobPoll {
    /// Still running: the tail of its output so far.
    Running(String),
    /// Finished; handed out once.
    Finished(JonggrangExecOutcome),
}

pub(crate) fn poll_job(job: &str) -> Result<JobPoll, ExecError> {
    let mut jobs = lock_jobs();
    if let Some((_, outcome)) = jobs.finished.remove(job) {
        return Ok(JobPoll::Finished(outcome));
    }
    if let Some(progress) = jobs.running.get(job) {
        let bytes = progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        return Ok(JobPoll::Running(tail(&bytes, PROGRESS_MAX_BYTES)));
    }
    Err(("not_found", format!("no jonggrang job {job:?}")))
}

/// Root of the jonggrang project containing `cwd` on this machine: the
/// nearest ancestor holding a `.jonggrang/` directory.
pub(crate) fn project_root(cwd: &str) -> Option<String> {
    let path = Path::new(cwd);
    if !path.is_absolute() {
        return None;
    }
    path.ancestors()
        .find(|dir| dir.join(".jonggrang").is_dir())
        .map(|dir| dir.display().to_string())
}

/// The `jonggrang.root` answer for `cwds`.
pub(crate) fn resolve_roots(cwds: &[String]) -> Result<ResponseResult, ExecError> {
    if cwds.len() > JONGGRANG_ROOT_MAX_CWDS {
        return Err((
            "invalid_request",
            format!("jonggrang.root takes at most {JONGGRANG_ROOT_MAX_CWDS} directories"),
        ));
    }
    let roots = cwds
        .iter()
        .map(|cwd| JonggrangRootEntry {
            cwd: cwd.clone(),
            root: project_root(cwd),
        })
        .collect();
    let exe = jonggrang_exe().ok();
    let exe_on_path = exe.as_deref().is_some_and(on_path);
    Ok(ResponseResult::JonggrangRoot {
        roots,
        exe: exe.map(|exe| exe.display().to_string()),
        exe_on_path,
    })
}

/// Whether `jonggrang` on PATH is `exe`.
fn on_path(exe: &Path) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let Ok(exe) = std::fs::canonicalize(exe) else {
        return false;
    };
    std::env::split_paths(&path)
        .map(|dir| dir.join("jonggrang"))
        .find(|candidate| candidate.is_file())
        .and_then(|candidate| std::fs::canonicalize(candidate).ok())
        .is_some_and(|found| found == exe)
}

impl App {
    pub(super) fn handle_jonggrang_exec(
        &mut self,
        id: String,
        params: JonggrangExecParams,
    ) -> String {
        match start_job(&params) {
            Ok(job) => encode_success(id, ResponseResult::JonggrangExecStarted { job }),
            Err((code, message)) => encode_error(id, code, message),
        }
    }

    pub(super) fn handle_jonggrang_root(
        &mut self,
        id: String,
        params: JonggrangRootParams,
    ) -> String {
        match resolve_roots(&params.cwds) {
            Ok(result) => encode_success(id, result),
            Err((code, message)) => encode_error(id, code, message),
        }
    }

    pub(super) fn handle_jonggrang_exec_result(
        &mut self,
        id: String,
        params: JonggrangExecResultParams,
    ) -> String {
        match poll_job(&params.job) {
            Ok(poll) => {
                let (outcome, progress) = match poll {
                    JobPoll::Running(progress) => (None, Some(progress)),
                    JobPoll::Finished(outcome) => (Some(outcome), None),
                };
                encode_success(
                    id,
                    ResponseResult::JonggrangExecResult {
                        job: params.job,
                        outcome,
                        progress,
                    },
                )
            }
            Err((code, message)) => encode_error(id, code, message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(root: &str, args: &[&str]) -> JonggrangExecParams {
        JonggrangExecParams {
            root: root.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    fn wait(job: &str) -> JonggrangExecOutcome {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let JobPoll::Finished(outcome) = poll_job(job).expect("job known") {
                return outcome;
            }
            assert!(Instant::now() < deadline, "job {job} did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn exec_rejects_commands_off_the_allowlist_before_running_anything() {
        let root = std::env::temp_dir().display().to_string();
        let err = start_job(&params(&root, &["task", "done"])).unwrap_err();
        assert_eq!(err.0, "invalid_request");
        assert!(err.1.contains("task done"), "{}", err.1);
        let err = start_job(&params("relative/dir", &["clone"])).unwrap_err();
        assert_eq!(err.0, "invalid_request");
        // The test binary is not jonggrang: an allowed command is refused, not run.
        let err = start_job(&params(&root, &["clone", "list"])).unwrap_err();
        assert_eq!(err.0, "jonggrang_unavailable");
    }

    #[cfg(unix)]
    #[test]
    fn exec_runs_in_root_with_root_flag_and_reports_once() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("candi-jg-exec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fake-jonggrang");
        std::fs::write(
            &exe,
            "#!/bin/sh\necho \"args: $*\"\necho \"cwd: $(pwd)\"\necho \"jg_root: ${JG_ROOT:-unset}\"\necho oops >&2\nexit 3\n",
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().display().to_string();

        let job = start_job_with(exe, &params(&root, &["clone", "feat"])).unwrap();
        let outcome = wait(&job);
        assert!(!outcome.success);
        assert_eq!(outcome.exit_code, Some(3));
        assert!(
            outcome
                .stdout
                .contains(&format!("args: --root {root} clone feat")),
            "{}",
            outcome.stdout
        );
        assert!(
            outcome.stdout.contains(&format!("cwd: {root}")),
            "{}",
            outcome.stdout
        );
        assert!(
            outcome.stdout.contains("jg_root: unset"),
            "{}",
            outcome.stdout
        );
        assert_eq!(outcome.stderr.trim(), "oops");
        // Handed out once.
        assert_eq!(poll_job(&job).unwrap_err().0, "not_found");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_running_job_reports_its_output_so_far() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("candi-jg-progress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fake-jonggrang");
        let gate = dir.join("gate");
        std::fs::write(
            &exe,
            format!(
                "#!/bin/sh\necho starting lead\necho warn >&2\nwhile [ ! -e '{}' ]; do sleep 0.02; done\necho done\n",
                gate.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().display().to_string();

        let job = start_job_with(exe, &params(&root, &["up"])).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match poll_job(&job).expect("job known") {
                JobPoll::Running(progress)
                    if progress.contains("starting lead") && progress.contains("warn") =>
                {
                    break
                }
                JobPoll::Running(_) => {}
                JobPoll::Finished(outcome) => panic!("finished early: {outcome:?}"),
            }
            assert!(Instant::now() < deadline, "no progress");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::write(&gate, "").unwrap();
        let outcome = wait(&job);
        assert!(outcome.success);
        assert_eq!(outcome.stdout, "starting lead\ndone\n");
        assert_eq!(outcome.stderr, "warn\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn root_resolves_on_the_server_filesystem() {
        let dir = std::env::temp_dir().join(format!("candi-jg-rootq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".jonggrang")).unwrap();
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        let root = dir.display().to_string();
        let nested = dir.join("a/b").display().to_string();
        let ResponseResult::JonggrangRoot {
            roots,
            exe,
            exe_on_path,
        } = resolve_roots(&[nested.clone(), "/".to_owned(), "relative".to_owned()]).unwrap()
        else {
            panic!("jonggrang root result");
        };
        assert_eq!(roots[0].root.as_deref(), Some(root.as_str()));
        assert_eq!(roots[0].cwd, nested);
        assert_eq!(roots[1].root, None);
        assert_eq!(roots[2].root, None);
        // The test binary is not jonggrang.
        assert_eq!(exe, None);
        assert!(!exe_on_path);
        assert_eq!(
            resolve_roots(&vec![root; JONGGRANG_ROOT_MAX_CWDS + 1])
                .unwrap_err()
                .0,
            "invalid_request"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_keeps_the_end_at_a_line_start() {
        assert_eq!(tail(b"a\nb\n", 10), "a\nb\n");
        assert_eq!(tail(b"first line\nsecond\n", 9), "second\n");
    }
}

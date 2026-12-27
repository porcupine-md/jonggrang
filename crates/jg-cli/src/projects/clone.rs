//! `jonggrang projects clone <url> [--dir <path>]`: the Open project
//! picker's git import, run on the server (through `jonggrang.exec`, so a
//! client of `attach --remote` clones on the host where the team runs).
//! The repository lands in `<projects dir>/<repo name>`: `--dir`, else
//! `projects.dir` (or the older `projects.clone_dir`) in the global team
//! file, else `~/workspaces`; `projects new` without a parent uses the same
//! folder. git
//! never waits for a password (no terminal prompt, no askpass, ssh in batch
//! mode) and is killed after [`TIMEOUT`]. Docs: docs/sessions.md "Clone a
//! repository".
use anyhow::Context;
use serde_json::json;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Longest URL accepted.
pub const MAX_URL: usize = 2048;

/// The default clone folder under $HOME.
pub const DEFAULT_DIR: &str = "~/workspaces";

/// How long one clone may run before its process group is killed.
pub const TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Most `<name>-N` candidates tried when the name is taken.
const MAX_SUFFIX: usize = 100;

/// Characters a host or user may hold in the scp-like `user@host:path`.
fn host_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')
}

/// A shorthand `owner/repo` part.
fn short_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.starts_with(['.', '-'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// The authority of `scheme://authority/path` is sane: not empty, no
/// whitespace, neither it nor its host (after `user@`) starts with `-`.
fn authority_ok(auth: &str) -> bool {
    let host = auth.rsplit('@').next().unwrap_or(auth);
    !auth.is_empty()
        && !host.is_empty()
        && !auth.starts_with('-')
        && !host.starts_with('-')
        && !auth.chars().any(char::is_whitespace)
}

/// Check `input` and return the URL git is given: `owner/repo` becomes
/// `https://github.com/owner/repo`, everything else accepted is passed as
/// typed (trimmed). Accepted: `https://`, `http://`, `ssh://`, `file://`
/// URLs, `user@host:path`, absolute local paths and the shorthand.
/// Refused: transports such as `ext::`/`fd::`, a leading `-`, control
/// characters, whitespace outside the path, over [`MAX_URL`] bytes.
pub fn normalize(input: &str) -> anyhow::Result<String> {
    let url = input.trim();
    if url.is_empty() {
        anyhow::bail!("type a git URL, a path or owner/repo");
    }
    if url.len() > MAX_URL {
        anyhow::bail!("the URL is longer than {MAX_URL} characters");
    }
    if url.starts_with('-') {
        anyhow::bail!("a URL cannot start with '-'");
    }
    if url.chars().any(char::is_control) {
        anyhow::bail!("the URL holds control characters");
    }
    if url.contains("::") {
        anyhow::bail!("git transports such as ext:: and fd:: are refused");
    }
    for scheme in ["https://", "http://", "ssh://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            let (auth, path) = rest.split_once('/').unwrap_or((rest, ""));
            if !authority_ok(auth) {
                anyhow::bail!("{url}: not a valid host");
            }
            if path.trim_matches('/').is_empty() {
                anyhow::bail!("{url}: no repository path");
            }
            return Ok(url.to_string());
        }
    }
    if let Some(rest) = url.strip_prefix("file://") {
        if !rest.starts_with('/') || rest.trim_matches('/').is_empty() {
            anyhow::bail!("{url}: a file:// URL needs an absolute path");
        }
        return Ok(url.to_string());
    }
    if url.starts_with('/') {
        if url.trim_matches('/').is_empty() {
            anyhow::bail!("{url}: not a repository path");
        }
        return Ok(url.to_string());
    }
    if let Some((owner, repo)) = url.split_once('/') {
        if short_part(owner) && short_part(repo) {
            return Ok(format!("https://github.com/{owner}/{repo}"));
        }
    }
    // scp-like: user@host:path
    if let Some((user_host, path)) = url.split_once(':') {
        if let Some((user, host)) = user_host.split_once('@') {
            if !user.is_empty()
                && !host.is_empty()
                && !host.starts_with('-')
                && user.chars().all(host_char)
                && host.chars().all(host_char)
                && !path.trim_matches('/').is_empty()
                && !path.starts_with('-')
            {
                return Ok(url.to_string());
            }
        }
    }
    anyhow::bail!(
        "{url}: not a git URL (use https://…, ssh://…, git@host:owner/repo, \
         file://…, an absolute path or owner/repo)"
    )
}

/// The folder name for `url`: its last path segment, `.git` stripped,
/// other characters than `[A-Za-z0-9._-]` turned into `-`; `repo` when
/// nothing is left.
pub fn repo_name(url: &str) -> String {
    let trimmed = url.trim_end_matches('/');
    let last = trimmed.rsplit(['/', ':']).next().unwrap_or(trimmed);
    let last = last.strip_suffix(".git").unwrap_or(last);
    let name: String = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_start_matches(['.', '-']).to_string();
    if name.is_empty() {
        "repo".to_string()
    } else {
        name
    }
}

/// Two remotes name the same repository: equal after dropping a trailing
/// `/` and `.git`.
fn same_remote(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let s = s.trim().trim_end_matches('/');
        s.strip_suffix(".git").unwrap_or(s).to_string()
    };
    norm(a) == norm(b)
}

/// The `origin` URL of the clone at `dir`, if it is one.
fn origin_of(git: &Path, dir: &Path) -> Option<String> {
    if !dir.join(".git").exists() {
        return None;
    }
    let out = Command::new(git)
        .arg("-C")
        .arg(dir)
        .args(["config", "--get", "remote.origin.url"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Where to clone `url` under `base`: `Ok((dir, true))` when a clone of the
/// same remote already sits at `<name>` (or `<name>-N`), else the first
/// free one of `<name>`, `<name>-2`, `<name>-3` ….
pub fn target(git: &Path, base: &Path, name: &str, url: &str) -> anyhow::Result<(PathBuf, bool)> {
    for n in 1..=MAX_SUFFIX {
        let dir = if n == 1 {
            base.join(name)
        } else {
            base.join(format!("{name}-{n}"))
        };
        if !dir.exists() && dir.symlink_metadata().is_err() {
            return Ok((dir, false));
        }
        if origin_of(git, &dir).is_some_and(|o| same_remote(&o, url)) {
            return Ok((dir, true));
        }
    }
    anyhow::bail!(
        "{}: {name} … {name}-{MAX_SUFFIX} are all taken",
        base.display()
    )
}

/// The projects folder from the team file `file`: `projects.dir`, else
/// the older `projects.clone_dir` (lenient: an unreadable file or one
/// without either key gives `None`).
pub fn configured_dir(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let v: serde_yaml::Value = serde_yaml::from_str(&text).ok()?;
    let projects = v.get("projects")?;
    ["dir", "clone_dir"].iter().find_map(|key| {
        projects
            .get(key)?
            .as_str()
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty())
    })
}

/// The projects folder on this machine with no `--dir`: the global team
/// file's setting, else [`DEFAULT_DIR`] (`~` expanded with `home`).
pub fn projects_dir(home: &Path) -> anyhow::Result<PathBuf> {
    let config = crate::team::global_path().and_then(|f| configured_dir(&f));
    clone_dir(None, config, home)
}

/// The clone folder: `flag`, else `config`, else [`DEFAULT_DIR`], with `~`
/// expanded; it must be absolute.
pub fn clone_dir(
    flag: Option<&str>,
    config: Option<String>,
    home: &Path,
) -> anyhow::Result<PathBuf> {
    let typed = flag
        .map(str::to_string)
        .or(config)
        .unwrap_or_else(|| DEFAULT_DIR.to_string());
    let dir = super::browse::expand(typed.trim(), home);
    if !dir.is_absolute() {
        anyhow::bail!("clone folder {} is not an absolute path", dir.display());
    }
    Ok(dir)
}

/// Create `dir` (and its parents) with mode 0755 when missing.
pub fn ensure_dir(dir: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    if dir.is_dir() {
        return Ok(());
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(dir)
        .with_context(|| format!("create {}", dir.display()))
}

/// git's output says it needed credentials it could not get.
pub fn auth_failed(output: &str) -> bool {
    let o = output.to_ascii_lowercase();
    [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "permission denied, please try again",
        "host key verification failed",
        "repository not found",
        "could not read from remote repository",
        "invalid username or password",
    ]
    .iter()
    .any(|p| o.contains(p))
}

/// The hint printed after an authentication failure.
pub fn auth_hint(url: &str) -> String {
    format!(
        "{url} needs credentials on this machine (a private repository?): \
         log in here first, e.g. `gh auth login` for GitHub over https, or \
         add an SSH key for the host (`ssh -T git@<host>` should work without \
         a prompt), then clone again"
    )
}

/// How the clone ended.
#[derive(Debug)]
pub enum Outcome {
    Cloned,
    Failed { code: Option<i32>, output: String },
    TimedOut,
}

/// Run `git clone` of `url` into `dest` without ever prompting: progress
/// goes to `progress` as git writes it, the last 16 KiB are kept for the
/// failure message. The process group is killed after `timeout`.
pub fn run_git(
    git: &Path,
    url: &str,
    dest: &Path,
    timeout: Duration,
    progress: &mut (dyn Write + Send),
) -> anyhow::Result<Outcome> {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(git);
    cmd.args(["-c", "core.askPass=", "clone", "--progress", "--"])
        .arg(url)
        .arg(dest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .env_remove("GIT_ASKPASS")
        .env_remove("SSH_ASKPASS")
        .envs([
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GCM_INTERACTIVE", "never"),
            ("SSH_ASKPASS_REQUIRE", "never"),
        ])
        .process_group(0);
    if std::env::var_os("GIT_SSH_COMMAND").is_none_or(|v| v.is_empty()) {
        cmd.envs([("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")]);
    }
    let mut child = spawn_retry(&mut cmd).with_context(|| format!("run {}", git.display()))?;
    let mut stderr = child.stderr.take().expect("piped stderr");
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let reader = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    const KEEP: usize = 16 * 1024;
    let mut tail: Vec<u8> = Vec::new();
    let deadline = Instant::now() + timeout;
    let mut forward = |chunk: Vec<u8>, tail: &mut Vec<u8>| {
        let _ = progress.write_all(&chunk);
        let _ = progress.flush();
        tail.extend_from_slice(&chunk);
        if tail.len() > KEEP {
            tail.drain(..tail.len() - KEEP);
        }
    };
    let status = loop {
        while let Ok(chunk) = rx.try_recv() {
            forward(chunk, &mut tail);
        }
        if let Some(st) = child.try_wait()? {
            break Some(st);
        }
        if Instant::now() >= deadline {
            kill_group(child.id());
            let _ = child.wait();
            break None;
        }
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
            forward(chunk, &mut tail);
        }
    };
    // The pipe closes once every process of the group is gone; a leftover
    // grandchild holding it must not hang us.
    if status.is_some() {
        let _ = reader.join();
    }
    while let Ok(chunk) = rx.try_recv() {
        forward(chunk, &mut tail);
    }
    Ok(match status {
        None => Outcome::TimedOut,
        Some(st) if st.success() => Outcome::Cloned,
        Some(st) => Outcome::Failed {
            code: st.code(),
            output: String::from_utf8_lossy(&tail).into_owned(),
        },
    })
}

/// Spawn, retrying a few times on ETXTBSY (a script written by another
/// thread a moment ago).
fn spawn_retry(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(26) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            r => return r,
        }
    }
}

fn kill_group(pid: u32) {
    // SAFETY: kill(2) on the process group created with process_group(0).
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
}

/// What a clone produced.
#[derive(Debug, Clone, PartialEq)]
pub struct Cloned {
    pub path: PathBuf,
    pub name: String,
    pub existing: bool,
    pub url: String,
}

impl Cloned {
    pub fn to_json(&self) -> serde_json::Value {
        json!({
            "path": self.path,
            "name": self.name,
            "existing": self.existing,
            "url": self.url,
        })
    }
}

/// Clone `input` into `base` with `git` (see the module doc). A failed
/// clone leaves no folder behind.
pub fn clone(
    git: &Path,
    input: &str,
    base: &Path,
    timeout: Duration,
    progress: &mut (dyn Write + Send),
) -> anyhow::Result<Cloned> {
    let url = normalize(input)?;
    ensure_dir(base)?;
    let base = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
    let (dest, existing) = target(git, &base, &repo_name(&url), &url)?;
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if existing {
        let _ = writeln!(progress, "{} is already a clone of {url}", dest.display());
        return Ok(Cloned {
            path: dest,
            name,
            existing: true,
            url,
        });
    }
    let outcome = run_git(git, &url, &dest, timeout, progress);
    let cleanup = || {
        if dest.exists() {
            let _ = std::fs::remove_dir_all(&dest);
        }
    };
    match outcome {
        Ok(Outcome::Cloned) => Ok(Cloned {
            path: std::fs::canonicalize(&dest).unwrap_or(dest),
            name,
            existing: false,
            url,
        }),
        Ok(Outcome::TimedOut) => {
            cleanup();
            anyhow::bail!(
                "git clone {url} did not finish within {} minutes: stopped",
                timeout.as_secs() / 60
            )
        }
        Ok(Outcome::Failed { code, output }) => {
            cleanup();
            if auth_failed(&output) {
                anyhow::bail!("{}", auth_hint(&url));
            }
            let last = output
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("no output");
            anyhow::bail!(
                "git clone {url} failed (exit {}): {last}",
                code.map_or("signal".to_string(), |c| c.to_string())
            )
        }
        Err(e) => {
            cleanup();
            Err(e)
        }
    }
}

/// What a clone of `input` into `base` would do, without cloning or
/// creating anything: the same [`Cloned`] fields (`existing: true` when a
/// clone of the same remote is already there). The picker shows it while
/// the URL is typed.
pub fn plan(git: &Path, input: &str, base: &Path) -> anyhow::Result<Cloned> {
    let url = normalize(input)?;
    let base = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
    let (path, existing) = target(git, &base, &repo_name(&url), &url)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Cloned {
        path,
        name,
        existing,
        url,
    })
}

/// This machine's host name (empty when unknown).
pub fn host_name() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most buf.len() bytes into buf.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc != 0 {
        return String::new();
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).trim().to_string()
}

/// `jonggrang projects clone <url> [--dir <path>] [--dry-run] [--json]`.
pub fn run(input: &str, dir: Option<&str>, dry_run: bool, json: bool) -> anyhow::Result<i32> {
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .context("$HOME is not set")?;
    let config = crate::team::global_path().and_then(|f| configured_dir(&f));
    let base = clone_dir(dir, config, &home)?;
    if dry_run {
        let plan = plan(Path::new("git"), input, &base)?;
        if json {
            let mut doc = plan.to_json();
            doc["clone_dir"] = json!(base);
            doc["host"] = json!(host_name());
            doc["dry_run"] = json!(true);
            crate::task::print_json(&doc);
        } else if plan.existing {
            println!("{} (already a clone of {})", plan.path.display(), plan.url);
        } else {
            println!("{}", plan.path.display());
        }
        return Ok(0);
    }
    let mut err = std::io::stderr();
    let done = clone(Path::new("git"), input, &base, TIMEOUT, &mut err)?;
    if let Some(file) = super::global_path() {
        if let Err(e) = super::record_in(&file, &done.path, None, super::now()) {
            eprintln!("warning: recent projects: {e:#}");
        }
    }
    if json {
        crate::task::print_json(&done.to_json());
    } else {
        println!("{}", done.path.display());
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(args: &[&str], cwd: &Path) {
        let st = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .envs([
                ("GIT_AUTHOR_NAME", "t"),
                ("GIT_AUTHOR_EMAIL", "t@t"),
                ("GIT_COMMITTER_NAME", "t"),
                ("GIT_COMMITTER_EMAIL", "t@t"),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?}");
    }

    /// A bare repository `<base>/src/<name>.git` with one commit.
    fn bare(base: &Path, name: &str) -> PathBuf {
        let work = base.join("work").join(name);
        std::fs::create_dir_all(&work).unwrap();
        git(&["init", "-q", "-b", "main"], &work);
        std::fs::write(work.join("README"), "hi\n").unwrap();
        git(&["add", "README"], &work);
        git(&["commit", "-q", "-m", "init"], &work);
        let bare = base.join("src").join(format!("{name}.git"));
        std::fs::create_dir_all(bare.parent().unwrap()).unwrap();
        git(
            &[
                "clone",
                "-q",
                "--bare",
                work.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
            base,
        );
        bare
    }

    fn quiet() -> Vec<u8> {
        Vec::new()
    }

    #[test]
    fn accepts_urls_paths_and_shorthand() {
        for ok in [
            "https://github.com/a/b",
            "http://example.com/x/y.git",
            "ssh://git@example.com/a/b.git",
            "ssh://example.com:2222/a/b",
            "git@github.com:owner/repo.git",
            "git@github.com:owner/repo",
            "file:///srv/git/r.git",
            "/srv/git/my repo",
            "  https://github.com/a/b  ",
        ] {
            assert!(normalize(ok).is_ok(), "{ok}: {:?}", normalize(ok));
        }
        assert_eq!(
            normalize("owner/repo").unwrap(),
            "https://github.com/owner/repo"
        );
        assert_eq!(
            normalize("some-org/my.repo_1").unwrap(),
            "https://github.com/some-org/my.repo_1"
        );
    }

    #[test]
    fn refuses_the_rest() {
        let long = format!("https://h/{}", "a".repeat(MAX_URL));
        for bad in [
            "",
            "ext::sh -c touch% /tmp/pwned",
            "fd::17",
            "-uhttps://x/y",
            "--upload-pack=touch /tmp/x",
            "https://exa mple.com/a/b",
            "https://example.com/a\nb",
            "https://example.com/a\x07",
            "https://-oProxyCommand=x/a",
            "ssh://-oProxyCommand=x/a",
            "ssh://user@-oProxy/a",
            "git@-oProxy:a/b",
            "https://example.com",
            "file://relative/path",
            "relative/path/deeper",
            "owner/repo with space",
            "-/repo",
            "foo",
            "ftp://example.com/a",
            "C:\\repo",
            long.as_str(),
        ] {
            assert!(normalize(bad).is_err(), "{bad:?} accepted");
        }
    }

    #[test]
    fn names_from_urls() {
        assert_eq!(repo_name("https://github.com/a/b.git"), "b");
        assert_eq!(repo_name("https://github.com/a/b/"), "b");
        assert_eq!(repo_name("git@github.com:owner/repo.git"), "repo");
        assert_eq!(repo_name("git@host:repo.git"), "repo");
        assert_eq!(repo_name("/srv/git/my repo"), "my-repo");
        assert_eq!(repo_name("file:///srv/.hidden.git"), "hidden");
        assert_eq!(repo_name("https://h/a/.git"), "repo");
        assert_eq!(repo_name("https://h/a/ünï"), "n-");
    }

    #[test]
    fn clone_dir_flag_then_config_then_default() {
        let home = Path::new("/home/me");
        assert_eq!(
            clone_dir(Some("/x"), Some("~/c".into()), home).unwrap(),
            PathBuf::from("/x")
        );
        assert_eq!(
            clone_dir(None, Some("~/c".into()), home).unwrap(),
            PathBuf::from("/home/me/c")
        );
        assert_eq!(
            clone_dir(None, None, home).unwrap(),
            PathBuf::from("/home/me/workspaces")
        );
        assert!(clone_dir(Some("rel"), None, home).is_err());

        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("jonggrang.yaml");
        std::fs::write(&f, "# mine\nprojects:\n  clone_dir: ~/code # here\n").unwrap();
        assert_eq!(configured_dir(&f).as_deref(), Some("~/code"));
        std::fs::write(&f, "projects:\n  clone_dir: ~/old\n  dir: ~/new\n").unwrap();
        assert_eq!(configured_dir(&f).as_deref(), Some("~/new"), "dir wins");
        std::fs::write(&f, "projects:\n  dir: ''\n  clone_dir: ~/old\n").unwrap();
        assert_eq!(configured_dir(&f).as_deref(), Some("~/old"));
        std::fs::write(&f, "max_agents: 3\n").unwrap();
        assert_eq!(configured_dir(&f), None);
        assert_eq!(configured_dir(&t.path().join("missing.yaml")), None);
    }

    #[test]
    fn clones_a_local_repo_by_path_and_file_url_then_reuses_it() {
        let t = tempfile::tempdir().unwrap();
        let src = bare(t.path(), "demo");
        let base = t.path().join("ws/nested");
        let git = Path::new("git");
        let mut out = quiet();

        let a = clone(git, src.to_str().unwrap(), &base, TIMEOUT, &mut out).unwrap();
        assert!(!a.existing);
        assert_eq!(a.name, "demo");
        assert!(a.path.join("README").is_file());
        assert_eq!(a.path, std::fs::canonicalize(base.join("demo")).unwrap());
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&base).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755 & !umask_bits(), "created 0755 (minus umask)");

        // Same remote again: reused, not cloned twice.
        let b = clone(git, src.to_str().unwrap(), &base, TIMEOUT, &mut out).unwrap();
        assert!(b.existing);
        assert_eq!(b.path, a.path);

        // The file:// form of the same repo is another remote string: a
        // fresh clone next to it.
        let url = format!("file://{}", src.display());
        let c = clone(git, &url, &base, TIMEOUT, &mut out).unwrap();
        assert!(!c.existing);
        assert_eq!(c.name, "demo-2");
        assert!(c.path.join("README").is_file());
        let d = clone(git, &url, &base, TIMEOUT, &mut out).unwrap();
        assert!(d.existing, "found at demo-2");
        assert_eq!(d.path, c.path);
        assert_eq!(c.to_json()["existing"], false);
        assert_eq!(d.to_json()["name"], "demo-2");
    }

    fn umask_bits() -> u32 {
        // SAFETY: umask(2) read-and-restore.
        unsafe {
            let m = libc::umask(0o022);
            libc::umask(m);
            m as u32
        }
    }

    #[test]
    fn plan_names_the_target_without_cloning() {
        let t = tempfile::tempdir().unwrap();
        let src = bare(t.path(), "demo");
        let base = t.path().join("ws");
        let git = Path::new("git");
        let p = plan(git, src.to_str().unwrap(), &base).unwrap();
        assert_eq!((p.name.as_str(), p.existing), ("demo", false));
        assert_eq!(p.path, base.join("demo"));
        assert!(!base.exists(), "a plan creates nothing");
        let mut out = quiet();
        let done = clone(git, src.to_str().unwrap(), &base, TIMEOUT, &mut out).unwrap();
        let again = plan(git, src.to_str().unwrap(), &base).unwrap();
        assert!(again.existing);
        assert_eq!(again.path, done.path);
        let other = plan(git, &format!("file://{}", src.display()), &base).unwrap();
        assert_eq!((other.name.as_str(), other.existing), ("demo-2", false));
        assert!(plan(git, "ext::sh", &base).is_err());
        assert_eq!(
            plan(git, "owner/repo", &base).unwrap().url,
            "https://github.com/owner/repo"
        );
    }

    #[test]
    fn a_taken_name_gets_a_suffix() {
        let t = tempfile::tempdir().unwrap();
        let src = bare(t.path(), "proj");
        let base = t.path().join("ws");
        std::fs::create_dir_all(base.join("proj")).unwrap();
        std::fs::write(base.join("proj/notes.txt"), "mine").unwrap();
        let mut out = quiet();
        let c = clone(
            Path::new("git"),
            src.to_str().unwrap(),
            &base,
            TIMEOUT,
            &mut out,
        )
        .unwrap();
        assert_eq!(c.name, "proj-2");
        assert!(!c.existing);
        assert_eq!(
            std::fs::read_to_string(base.join("proj/notes.txt")).unwrap(),
            "mine",
            "untouched"
        );
    }

    /// A fake git: `clone` makes a partial folder, prints `msg` and exits 128.
    fn fake_git(dir: &Path, msg: &str) -> PathBuf {
        let p = dir.join("fake-git");
        let script = format!(
            "#!/bin/sh\n\
             for a; do last=\"$a\"; done\n\
             case \" $* \" in *\" clone \"*) mkdir -p \"$last/.git\"; echo partial > \"$last/junk\";; esac\n\
             echo \"Cloning into '$last'...\" >&2\n\
             printf '%s\\n' \"{msg}\" >&2\n\
             exit 128\n"
        );
        std::fs::write(&p, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn auth_failure_prints_a_hint_and_leaves_nothing() {
        let t = tempfile::tempdir().unwrap();
        let fake = fake_git(
            t.path(),
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
        );
        let base = t.path().join("ws");
        let mut out = quiet();
        let e = clone(&fake, "owner/private", &base, TIMEOUT, &mut out).unwrap_err();
        let msg = format!("{e:#}");
        assert!(msg.contains("gh auth login"), "{msg}");
        assert!(msg.contains("https://github.com/owner/private"), "{msg}");
        assert!(!base.join("private").exists(), "partial folder removed");
        assert!(
            String::from_utf8_lossy(&out).contains("Cloning into"),
            "progress streamed"
        );

        let fake = fake_git(t.path(), "fatal: repository is corrupt");
        let e = clone(&fake, "owner/other", &base, TIMEOUT, &mut out).unwrap_err();
        let msg = format!("{e:#}");
        assert!(msg.contains("exit 128") && msg.contains("corrupt"), "{msg}");
        assert!(!msg.contains("gh auth login"), "{msg}");
        assert!(!base.join("other").exists());
    }

    #[test]
    fn ssh_never_prompts() {
        // An unreachable ssh host with BatchMode fails fast, never asks.
        let t = tempfile::tempdir().unwrap();
        let base = t.path().join("ws");
        let mut out = quiet();
        let start = Instant::now();
        let r = clone(
            Path::new("git"),
            "ssh://nobody@127.0.0.1:1/none/repo.git",
            &base,
            Duration::from_secs(60),
            &mut out,
        );
        assert!(r.is_err());
        assert!(start.elapsed() < Duration::from_secs(30));
        assert!(!base.join("repo").exists());
    }

    #[test]
    fn a_hung_git_is_killed_at_the_timeout() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("slow-git");
        std::fs::write(
            &p,
            "#!/bin/sh\nfor a; do last=\"$a\"; done\nmkdir -p \"$last\"\nsleep 30\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let base = t.path().join("ws");
        let mut out = quiet();
        let start = Instant::now();
        let e = clone(
            &p,
            "owner/slow",
            &base,
            Duration::from_millis(500),
            &mut out,
        )
        .unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(format!("{e:#}").contains("did not finish"), "{e:#}");
        assert!(!base.join("slow").exists());
    }

    #[test]
    fn auth_patterns() {
        assert!(auth_failed(
            "git@github.com: Permission denied (publickey)."
        ));
        assert!(auth_failed("remote: Repository not found.\nfatal: ..."));
        assert!(auth_failed("Host key verification failed."));
        assert!(!auth_failed("fatal: destination path exists"));
    }
}

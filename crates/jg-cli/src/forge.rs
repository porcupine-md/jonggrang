//! The code forge a project lives on: GitHub through `gh`, or GitLab
//! through `glab` (docs/forges.md). CI reactions (`crate::ci`) and issue
//! import (`crate::github`) talk to it only through [`Forge`].
//!
//! [`detect`] picks the forge: `forge: github|gitlab` in the team file,
//! else the host of the `origin` remote (github.com or a host in gh's
//! config: GitHub; gitlab.com, a host in glab's config or a host with
//! `gitlab` in its name: GitLab), else GitHub.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod github;
pub mod gitlab;
#[cfg(test)]
mod tests;

/// Which forge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Github,
    Gitlab,
}

impl Kind {
    /// `github` | `gitlab`, as in config and log lines.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Github => "github",
            Kind::Gitlab => "gitlab",
        }
    }
    /// The CLI it needs.
    pub fn cli(self) -> &'static str {
        match self {
            Kind::Github => "gh",
            Kind::Gitlab => "glab",
        }
    }
    /// The prefix of an imported issue's task id.
    pub fn task_prefix(self) -> &'static str {
        match self {
            Kind::Github => "gh",
            Kind::Gitlab => "gl",
        }
    }
    /// The issue search used without a query.
    pub fn default_query(self) -> &'static str {
        match self {
            Kind::Github => "is:open label:jonggrang",
            Kind::Gitlab => "label:jonggrang",
        }
    }
    /// What a review request is called.
    pub fn review_name(self) -> &'static str {
        match self {
            Kind::Github => "pull request",
            Kind::Gitlab => "merge request",
        }
    }
}

/// One CI run (a GitHub workflow run, a GitLab pipeline).
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub database_id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub workflow_name: String,
    /// queued | in_progress | completed …
    #[serde(default)]
    pub status: String,
    /// success | failure | cancelled | timed_out … (empty while running)
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub head_branch: String,
    #[serde(default)]
    pub url: String,
}

impl Run {
    pub fn completed(&self) -> bool {
        self.status == "completed"
    }
    pub fn failed(&self) -> bool {
        self.completed() && failed(&self.conclusion)
    }
    /// The workflow's name, else the run's.
    pub fn workflow(&self) -> &str {
        if self.workflow_name.is_empty() {
            &self.name
        } else {
            &self.workflow_name
        }
    }
}

/// A conclusion that asks for a fix (not `cancelled` or `skipped`).
pub fn failed(conclusion: &str) -> bool {
    matches!(conclusion, "failure" | "timed_out" | "startup_failure")
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Step {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub conclusion: String,
}

/// One job of a run.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Job {
    #[serde(default, rename = "databaseId")]
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub steps: Vec<Step>,
}

impl Job {
    pub fn failed_steps(&self) -> Vec<String> {
        self.steps
            .iter()
            .filter(|s| failed(&s.conclusion))
            .map(|s| s.name.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Author {
    #[serde(default)]
    pub login: String,
}

/// A comment on a pull or merge request.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Comment {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub author: Option<Author>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub url: String,
}

/// The branch's open pull or merge request.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pr {
    pub number: u64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub head_ref_oid: String,
    #[serde(default)]
    pub comments: Vec<Comment>,
}

/// One issue.
#[derive(Debug, Clone, Deserialize)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    pub url: String,
    #[serde(default)]
    pub author: Option<Author>,
}

impl Issue {
    /// The author's login, or `unknown`.
    pub fn login(&self) -> &str {
        self.author
            .as_ref()
            .map(|a| a.login.as_str())
            .filter(|l| !l.is_empty())
            .unwrap_or("unknown")
    }
}

/// What CI reactions and issue import need from a forge.
pub trait Forge: Send + Sync {
    fn kind(&self) -> Kind;
    /// `Ok` when the CLI is installed and logged in, else why not.
    fn check(&self, root: &Path) -> Result<(), String>;
    /// The runs for commit `sha`.
    fn runs(&self, root: &Path, sha: &str) -> anyhow::Result<Vec<Run>>;
    /// The jobs of `run`, with their steps.
    fn jobs(&self, root: &Path, run: &Run) -> anyhow::Result<Vec<Job>>;
    /// The log of each job in `jobs` (by job name), cleaned, oldest line
    /// first. A job whose log cannot be read is left out.
    fn failed_logs(&self, root: &Path, run: &Run, jobs: &[&Job]) -> HashMap<String, String>;
    /// The job's command from the CI config file, when it can be derived.
    fn job_command(&self, root: &Path, run: &Run, job: &Job) -> Option<String>;
    /// The current branch's open pull or merge request with its comments.
    fn review(&self, root: &Path) -> anyhow::Result<Option<Pr>>;
    /// Issues that match `query` (the forge's syntax, docs/forges.md).
    fn issues(&self, root: &Path, query: &str, limit: usize) -> anyhow::Result<Vec<Issue>>;
    /// Comment on the issue at `url`.
    fn comment(&self, root: &Path, url: &str, body: &str) -> anyhow::Result<()>;
    /// Close the issue at `url`.
    fn close(&self, root: &Path, url: &str) -> anyhow::Result<()>;
    /// Has `login` write access (GitHub write/maintain/admin, GitLab
    /// Developer or more)? A failed lookup is false.
    fn can_write(&self, root: &Path, login: &str) -> bool;
}

/// The forge of kind `kind`, its CLI found on PATH.
pub fn of(kind: Kind) -> Box<dyn Forge> {
    with_bin(kind, PathBuf::from(kind.cli()))
}

/// The forge of kind `kind` with its CLI at `bin` (tests use fakes).
pub fn with_bin(kind: Kind, bin: PathBuf) -> Box<dyn Forge> {
    match kind {
        Kind::Github => Box::new(github::GitHub::at(bin)),
        Kind::Gitlab => Box::new(gitlab::GitLab::at(bin)),
    }
}

/// The project's forge (see [`detect`]).
pub fn open(root: &Path) -> Box<dyn Forge> {
    of(detect(root))
}

/// `forge:` from the team file, else the `origin` remote's host.
pub fn detect(root: &Path) -> Kind {
    if let Some(k) = configured(root) {
        return k;
    }
    let host = remote_url(root).as_deref().and_then(host_of);
    match host {
        Some(h) => kind_for_host(&h, &cli_hosts("gh"), &cli_hosts("glab")),
        None => Kind::Github,
    }
}

/// `forge:` of the team file in use; only that key is read.
pub fn configured(root: &Path) -> Option<Kind> {
    let f = crate::team::Team::active_path(root)?;
    let src = std::fs::read_to_string(f).ok()?;
    from_yaml(&src)
}

/// The `forge:` key of a team file's text.
pub fn from_yaml(src: &str) -> Option<Kind> {
    let doc: serde_yaml::Value = serde_yaml::from_str(src).ok()?;
    serde_yaml::from_value(doc.get("forge")?.clone()).ok()
}

fn remote_url(root: &Path) -> Option<String> {
    let o = Command::new("git")
        .args(["remote", "get-url", "origin"])
        .current_dir(root)
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The host of a git remote URL: `https://h/…`, `ssh://git@h:22/…`,
/// `git@h:o/r.git`. Lowercase, without user and port.
pub fn host_of(url: &str) -> Option<String> {
    let rest = match url.split_once("://") {
        Some((_, r)) => r,
        None if url.contains(':') && !url.starts_with('/') => url,
        None => return None,
    };
    let auth = rest.split(['/', '?']).next()?;
    let auth = auth.rsplit_once('@').map(|(_, h)| h).unwrap_or(auth);
    let host = if url.contains("://") {
        auth.split(':').next()?
    } else {
        // scp form: host:path
        rest.rsplit_once('@')
            .map(|(_, h)| h)
            .unwrap_or(rest)
            .split(':')
            .next()?
    };
    let host = host.trim().to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// The forge for `host`, given the hosts gh and glab are set up for.
pub fn kind_for_host(host: &str, gh_hosts: &[String], glab_hosts: &[String]) -> Kind {
    if host == "github.com" || host.ends_with(".github.com") {
        Kind::Github
    } else if host == "gitlab.com" || glab_hosts.iter().any(|h| h == host) {
        Kind::Gitlab
    } else if gh_hosts.iter().any(|h| h == host) {
        Kind::Github
    } else if host.contains("gitlab") {
        Kind::Gitlab
    } else {
        Kind::Github
    }
}

/// The hosts `cli` (gh or glab) has in its config file.
fn cli_hosts(cli: &str) -> Vec<String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".config")));
    let file = match cli {
        "gh" => std::env::var_os("GH_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| xdg.map(|x| x.join("gh")))
            .map(|d| d.join("hosts.yml")),
        _ => std::env::var_os("GLAB_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| xdg.map(|x| x.join("glab-cli")))
            .map(|d| d.join("config.yml")),
    };
    let Some(src) = file.and_then(|f| std::fs::read_to_string(f).ok()) else {
        return vec![];
    };
    hosts_in(&src, cli == "glab")
}

/// Host names in gh's hosts.yml (top-level keys) or glab's config.yml (keys
/// of `hosts:`).
pub fn hosts_in(src: &str, glab: bool) -> Vec<String> {
    let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(src) else {
        return vec![];
    };
    let map = if glab { doc.get("hosts") } else { Some(&doc) };
    map.and_then(|m| m.as_mapping())
        .map(|m| {
            m.keys()
                .filter_map(|k| k.as_str().map(|s| s.to_lowercase()))
                .collect()
        })
        .unwrap_or_default()
}

/// Run `bin args` in `root`; stdout, or an error with stderr.
pub(crate) fn run(bin: &Path, root: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new(bin)
        .args(args)
        .current_dir(root)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GLAB_NO_PROMPT", "1")
        .env("NO_COLOR", "1")
        .output()
        .map_err(|e| anyhow::anyhow!("run {} {}: {e}", bin.display(), args.join(" ")))?;
    if !out.status.success() {
        anyhow::bail!(
            "{} {} failed: {}",
            bin.display(),
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `Ok` when `bin --version` and `bin auth status` succeed.
pub(crate) fn check_cli(bin: &Path, root: &Path, name: &str) -> Result<(), String> {
    match Command::new(bin)
        .arg("--version")
        .current_dir(root)
        .output()
    {
        Err(_) => return Err(format!("{name} is not installed (not found on PATH)")),
        Ok(o) if !o.status.success() => return Err(format!("{name} --version failed")),
        Ok(_) => {}
    }
    match Command::new(bin)
        .args(["auth", "status"])
        .current_dir(root)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GLAB_NO_PROMPT", "1")
        .output()
    {
        Ok(o) if o.status.success() => Ok(()),
        _ => Err(format!(
            "{name} is not logged in ({name} auth status failed)"
        )),
    }
}

/// A login safe to put in an API path.
pub(crate) fn safe_login(login: &str) -> bool {
    !login.is_empty()
        && login != "unknown"
        && login
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '[' | ']'))
        && !login.contains("..")
}

/// `jonggrang doctor`'s forge line: (detail, ok). Not ok means the CLI is
/// missing or logged out.
pub fn doctor_line(root: &Path) -> (String, bool) {
    let kind = detect(root);
    let how = if configured(root).is_some() {
        "forge: in jonggrang.yaml"
    } else {
        "from the origin remote"
    };
    match of(kind).check(root) {
        Ok(()) => (
            format!(
                "{} ({how}): {} is installed and logged in",
                kind.id(),
                kind.cli()
            ),
            true,
        ),
        Err(why) => (
            format!(
                "{} ({how}): {why}. CI reactions and issue import need it: run `{} auth login`",
                kind.id(),
                kind.cli()
            ),
            false,
        ),
    }
}

/// A JSON value as a string (`"x"` or `12`).
pub(crate) fn str_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

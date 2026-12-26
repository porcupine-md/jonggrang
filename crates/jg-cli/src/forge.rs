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

#[cfg(test)]
mod bot_tests;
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
    /// Events for the bot `login` since `since` (an RFC 3339 time; none:
    /// the recent ones), oldest first. A poll may return events it
    /// returned before: callers dedupe by [`Event::id`].
    fn events(&self, root: &Path, login: &str, since: Option<&str>) -> anyhow::Result<Vec<Event>>;
    /// Comment on issue or pull/merge request `number` (`pr` says which).
    fn reply(&self, root: &Path, number: u64, pr: bool, body: &str) -> anyhow::Result<()>;
    /// Open a pull/merge request from branch `head` into `base`; its URL.
    #[allow(dead_code)]
    fn create_pr(
        &self,
        root: &Path,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> anyhow::Result<String>;
    /// Post a review comment on pull/merge request `number`.
    fn review_comment(&self, root: &Path, number: u64, body: &str) -> anyhow::Result<()>;
    /// Check the head of pull/merge request `number` out into `dir` (a new
    /// directory with its own git repository: `git fetch` of the forge's
    /// PR ref from the origin remote). Never a worktree of `root`.
    fn checkout_pr(&self, root: &Path, number: u64, dir: &Path) -> anyhow::Result<()>;
    /// Who opened pull/merge request `number`, and whether it comes from a
    /// fork. Default: unsupported (callers then treat it as a fork by an
    /// unknown author).
    fn pr_meta(&self, _root: &Path, _number: u64) -> anyhow::Result<PrMeta> {
        anyhow::bail!("{} cannot read pull request details", self.kind().cli())
    }
    /// The unified diff of pull/merge request `number`. Default:
    /// unsupported.
    fn pr_diff(&self, _root: &Path, _number: u64) -> anyhow::Result<String> {
        anyhow::bail!("{} cannot read pull request diffs", self.kind().cli())
    }
    /// Whether pull/merge request `number` is open, merged or closed
    /// unmerged. Default: unsupported.
    fn pr_state(&self, _root: &Path, _number: u64) -> anyhow::Result<PrState> {
        anyhow::bail!("{} cannot read pull request states", self.kind().cli())
    }
}

/// Where a pull/merge request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrState {
    Open,
    Merged,
    /// Closed without merging.
    Closed,
}

/// What the bot's review needs to know about a pull/merge request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrMeta {
    /// Its author's login.
    pub author: String,
    /// The head branch lives in another repository (or one that is gone).
    pub fork: bool,
    /// Its title (untrusted text).
    pub title: String,
}

/// What brought a bot [`Event`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    /// The issue was assigned to the bot login; `author` is who assigned
    /// it (empty when the forge did not say).
    Assigned,
    /// A comment that mentions `@login`; `author` wrote it.
    Mention,
}

/// Something for the bot login (see `crate::bot`): an issue assigned to
/// it, or a comment on an issue or pull/merge request that mentions it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Unique per forge, stable across polls (`gh-comment:123`,
    /// `gh-assign:456`, `gl-todo:789` …): the bot handles each id once.
    pub id: String,
    pub kind: EventKind,
    /// The issue or pull/merge request number (GitLab: iid).
    pub number: u64,
    /// On a pull/merge request rather than an issue.
    pub pr: bool,
    pub author: String,
    /// The comment text (empty for an assignment).
    pub body: String,
    /// The comment's (or issue's) web URL.
    pub url: String,
    /// RFC 3339 time it happened.
    pub created: String,
}

/// Does `body` mention `@login` (case-insensitive, as a whole word)?
pub fn mentions(body: &str, login: &str) -> bool {
    let at = format!("@{}", login.to_ascii_lowercase());
    let lower = body.to_ascii_lowercase();
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    lower.match_indices(&at).any(|(i, m)| {
        let before = lower[..i].chars().next_back();
        let after = lower[i + m.len()..].chars().next();
        !before.is_some_and(|c| word(c) || c == '@') && !after.is_some_and(word)
    })
}

/// Fetch `refspec` from the `origin` remote of `root` into a new git
/// repository at `dir` and check it out (detached). `helper` is the git
/// credential helper to use (the forge CLI with the bot's login); the
/// user's own credential helpers are turned off. The CLI's variables go to
/// git too, since git runs the helper.
pub(crate) fn fetch_into(
    cli: &Cli,
    root: &Path,
    dir: &Path,
    refspec: &str,
    helper: &str,
) -> anyhow::Result<()> {
    let url = remote_url(root)
        .ok_or_else(|| anyhow::anyhow!("no origin remote in {}", root.display()))?;
    let busy = std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some());
    if busy {
        anyhow::bail!("{} exists and is not empty", dir.display());
    }
    std::fs::create_dir_all(dir)?;
    let git = |args: &[&str]| -> anyhow::Result<()> {
        let mut c = Command::new("git");
        for k in &cli.remove {
            c.env_remove(k);
        }
        c.envs(cli.env.iter().map(|(k, v)| (k, v)));
        c.env("GIT_TERMINAL_PROMPT", "0");
        let out = c
            .args(["-c", "credential.helper="])
            .args(["-c", &format!("credential.helper={helper}")])
            .args(args)
            .current_dir(dir)
            .output()?;
        if !out.status.success() {
            anyhow::bail!(
                "git {} failed: {}",
                args.first().copied().unwrap_or(""),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(())
    };
    git(&["init", "-q"])?;
    git(&["fetch", "-q", "--depth", "1", "--no-tags", &url, refspec])?;
    git(&["checkout", "-q", "--detach", "FETCH_HEAD"])
}

/// The first `http(s)://` URL on the last line that has one (what
/// `gh pr create` and `glab mr create` print).
pub(crate) fn last_url(out: &str) -> Option<String> {
    out.lines().rev().find_map(|l| {
        let i = l.find("https://").or_else(|| l.find("http://"))?;
        Some(l[i..].split_whitespace().next()?.to_string())
    })
}

/// The forge of kind `kind`, its CLI found on PATH.
pub fn of(kind: Kind) -> Box<dyn Forge> {
    with_bin(kind, PathBuf::from(kind.cli()))
}

/// The forge of kind `kind` with its CLI at `bin` (tests use fakes).
pub fn with_bin(kind: Kind, bin: PathBuf) -> Box<dyn Forge> {
    with_cli(kind, Cli::at(bin))
}

/// The forge of kind `kind` run as `cli` (the bot runs gh or glab with
/// its own config dir, see `crate::bot`).
pub fn with_cli(kind: Kind, cli: Cli) -> Box<dyn Forge> {
    match kind {
        Kind::Github => Box::new(github::GitHub::with(cli)),
        Kind::Gitlab => Box::new(gitlab::GitLab::with(cli)),
    }
}

/// How a forge CLI is run: its binary, plus variables set for it and
/// variables removed from it. Only the child process gets them: nothing
/// here touches jonggrang's own environment, so agents never inherit them.
#[derive(Debug, Clone, Default)]
pub struct Cli {
    pub bin: PathBuf,
    /// Set for the CLI (e.g. `GH_CONFIG_DIR`).
    pub env: Vec<(String, String)>,
    /// Removed from the CLI's environment (e.g. the user's `GH_TOKEN`,
    /// which gh would prefer over its config dir).
    pub remove: Vec<String>,
}

impl Cli {
    pub fn at(bin: impl Into<PathBuf>) -> Cli {
        Cli {
            bin: bin.into(),
            ..Cli::default()
        }
    }

    /// A command for the CLI with its variables applied.
    pub fn command(&self) -> Command {
        let mut c = Command::new(&self.bin);
        for k in &self.remove {
            c.env_remove(k);
        }
        c.envs(self.env.iter().map(|(k, v)| (k, v)));
        c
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
    run_cli(&Cli::at(bin), root, args)
}

/// Run `cli args` in `root` (with its variables); stdout, or an error
/// with stderr.
pub(crate) fn run_cli(cli: &Cli, root: &Path, args: &[&str]) -> anyhow::Result<String> {
    let bin = &cli.bin;
    let out = cli
        .command()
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

/// `Ok` when `cli --version` and `cli auth status` succeed.
pub(crate) fn check_cli(cli: &Cli, root: &Path, name: &str) -> Result<(), String> {
    match cli.command().arg("--version").current_dir(root).output() {
        Err(_) => return Err(format!("{name} is not installed (not found on PATH)")),
        Ok(o) if !o.status.success() => return Err(format!("{name} --version failed")),
        Ok(_) => {}
    }
    match cli
        .command()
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

/// Is RFC 3339 time `ts` earlier than `since`? Compared as instants, so
/// `…:00.840Z` and `…:00+07:00` order right. Unreadable: false (kept).
pub(crate) fn before(ts: &str, since: &str) -> bool {
    match (
        crate::report::parse_rfc3339(ts),
        crate::report::parse_rfc3339(since),
    ) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

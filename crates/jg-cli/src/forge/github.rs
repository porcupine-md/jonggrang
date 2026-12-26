//! GitHub through the gh CLI. Every call runs from the project root, so gh
//! finds the repository from its git remote.
use super::{
    check_cli, fetch_into, last_url, mentions, run_cli as run, safe_login, str_of, Cli, Event,
    EventKind, Forge, Issue, Job, Kind, Pr, PrMeta, PrState, Run,
};
use anyhow::Context;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// gh at a path (`gh` on PATH by default).
#[derive(Debug, Clone)]
pub struct GitHub {
    cli: Cli,
}

impl GitHub {
    /// Run as `cli` (its own variables, e.g. the bot's config dir).
    pub fn with(cli: Cli) -> GitHub {
        GitHub { cli }
    }

    fn gh(&self, root: &Path, args: &[&str]) -> anyhow::Result<String> {
        run(&self.cli, root, args)
    }
}

#[derive(Deserialize)]
struct Jobs {
    #[serde(default)]
    jobs: Vec<Job>,
}

impl Forge for GitHub {
    fn kind(&self) -> Kind {
        Kind::Github
    }

    fn check(&self, root: &Path) -> Result<(), String> {
        check_cli(&self.cli, root, "gh")
    }

    fn runs(&self, root: &Path, sha: &str) -> anyhow::Result<Vec<Run>> {
        let out = self.gh(
            root,
            &[
                "run",
                "list",
                "--commit",
                sha,
                "--limit",
                "50",
                "--json",
                "databaseId,name,workflowName,status,conclusion,headBranch,url",
            ],
        )?;
        serde_json::from_str(out.trim()).context("parse gh run list")
    }

    fn jobs(&self, root: &Path, r: &Run) -> anyhow::Result<Vec<Job>> {
        let id = r.database_id.to_string();
        let out = self.gh(root, &["run", "view", &id, "--json", "jobs"])?;
        let j: Jobs = serde_json::from_str(out.trim()).context("parse gh run view --json jobs")?;
        Ok(j.jobs)
    }

    fn failed_logs(&self, root: &Path, r: &Run, jobs: &[&Job]) -> HashMap<String, String> {
        // One call gives every failed step: `job<TAB>step<TAB>line`.
        let id = r.database_id.to_string();
        let Ok(log) = self.gh(root, &["run", "view", &id, "--log-failed"]) else {
            return HashMap::new();
        };
        jobs.iter()
            .map(|j| {
                (
                    j.name.clone(),
                    crate::ci::job_log(&log, &j.name, usize::MAX),
                )
            })
            .filter(|(_, l)| !l.is_empty())
            .collect()
    }

    fn job_command(&self, root: &Path, r: &Run, job: &Job) -> Option<String> {
        crate::ci::job_command(root, r.workflow(), &job.name, &job.failed_steps())
    }

    fn review(&self, root: &Path) -> anyhow::Result<Option<Pr>> {
        match self.gh(
            root,
            &["pr", "view", "--json", "number,url,headRefOid,comments"],
        ) {
            Ok(out) => Ok(Some(
                serde_json::from_str(out.trim()).context("parse gh pr view")?,
            )),
            // gh exits 1 when the branch has no pull request.
            Err(e) if format!("{e:#}").contains("no pull requests found") => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn issues(&self, root: &Path, query: &str, limit: usize) -> anyhow::Result<Vec<Issue>> {
        let out = self
            .gh(
                root,
                &[
                    "issue",
                    "list",
                    "--state",
                    "all",
                    "--search",
                    query,
                    "--limit",
                    &limit.to_string(),
                    "--json",
                    "number,title,body,url,author",
                ],
            )
            .context("gh issue list (install the GitHub CLI and run `gh auth login`)")?;
        serde_json::from_str(out.trim()).context("read the JSON from gh issue list")
    }

    fn comment(&self, root: &Path, url: &str, body: &str) -> anyhow::Result<()> {
        self.gh(root, &["issue", "comment", url, "--body", body])
            .map(drop)
    }

    fn close(&self, root: &Path, url: &str) -> anyhow::Result<()> {
        self.gh(root, &["issue", "close", url]).map(drop)
    }

    fn can_write(&self, root: &Path, login: &str) -> bool {
        if !safe_login(login) {
            return false;
        }
        let path = format!("repos/{{owner}}/{{repo}}/collaborators/{login}/permission");
        self.gh(root, &["api", &path])
            .is_ok_and(|out| write_permission(&out))
    }

    fn events(&self, root: &Path, login: &str, since: Option<&str>) -> anyhow::Result<Vec<Event>> {
        events(self, root, login, since)
    }

    fn reply(&self, root: &Path, number: u64, _pr: bool, body: &str) -> anyhow::Result<()> {
        // The issue comments API takes pull requests too.
        let path = format!("repos/{{owner}}/{{repo}}/issues/{number}/comments");
        let field = format!("body={body}");
        self.gh(root, &["api", "-X", "POST", &path, "-f", &field])
            .map(drop)
    }

    fn create_pr(
        &self,
        root: &Path,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> anyhow::Result<String> {
        let out = self.gh(
            root,
            &[
                "pr", "create", "--head", head, "--base", base, "--title", title, "--body", body,
            ],
        )?;
        last_url(&out).with_context(|| format!("no URL in gh pr create output: {}", out.trim()))
    }

    fn review_comment(&self, root: &Path, number: u64, body: &str) -> anyhow::Result<()> {
        let n = number.to_string();
        self.gh(root, &["pr", "review", &n, "--comment", "--body", body])
            .map(drop)
    }

    fn checkout_pr(&self, root: &Path, number: u64, dir: &Path) -> anyhow::Result<()> {
        let helper = format!(
            "!{} auth git-credential",
            crate::orchestrate::sh_quote(&self.cli.bin.to_string_lossy())
        );
        fetch_into(
            &self.cli,
            root,
            dir,
            &format!("refs/pull/{number}/head"),
            &helper,
        )
    }

    fn pr_meta(&self, root: &Path, number: u64) -> anyhow::Result<PrMeta> {
        let path = format!("repos/{{owner}}/{{repo}}/pulls/{number}");
        pr_meta(&self.gh(root, &["api", &path])?)
    }

    fn pr_diff(&self, root: &Path, number: u64) -> anyhow::Result<String> {
        self.gh(root, &["pr", "diff", &number.to_string()])
    }

    fn pr_state(&self, root: &Path, number: u64) -> anyhow::Result<PrState> {
        let path = format!("repos/{{owner}}/{{repo}}/pulls/{number}");
        pr_state(&self.gh(root, &["api", &path])?)
    }
}

/// Parse `gh api repos/{owner}/{repo}/pulls/N` into its [`PrState`]: a
/// closed pull request with `merged` (or a `merged_at`) was merged.
pub fn pr_state(reply: &str) -> anyhow::Result<PrState> {
    let v: Value = serde_json::from_str(reply.trim()).context("parse gh api pulls")?;
    let merged = v["merged"].as_bool() == Some(true) || v["merged_at"].is_string();
    match v["state"].as_str() {
        _ if merged => Ok(PrState::Merged),
        Some("open") => Ok(PrState::Open),
        Some("closed") => Ok(PrState::Closed),
        other => anyhow::bail!("unknown pull request state {other:?}"),
    }
}

/// Parse `gh api repos/{owner}/{repo}/pulls/N`. A head repository that is
/// gone (`null`) or differs from the base one is a fork.
pub fn pr_meta(reply: &str) -> anyhow::Result<PrMeta> {
    let v: Value = serde_json::from_str(reply.trim()).context("parse gh api pulls")?;
    let author = v["user"]["login"].as_str().unwrap_or("").to_string();
    let head = v["head"]["repo"]["full_name"].as_str();
    let base = v["base"]["repo"]["full_name"].as_str();
    let fork = match (head, base) {
        (Some(h), Some(b)) => !h.eq_ignore_ascii_case(b),
        _ => true,
    };
    Ok(PrMeta {
        author,
        fork,
        title: v["title"].as_str().unwrap_or("").to_string(),
    })
}

/// Does a GitHub collaborator permission reply grant write or more?
pub fn write_permission(reply: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(reply.trim()) else {
        return false;
    };
    let ok = |k: &str| matches!(v[k].as_str(), Some("admin" | "maintain" | "write"));
    ok("permission") || ok("role_name")
}

/// Events for the bot. Assignments come from `issues?assignee=` plus each
/// issue's events (for who assigned it); mentions from the repository's
/// issue comments (`issues/comments?since=`, which covers comments on
/// issues and pull requests alike). Not notifications: fine-grained tokens
/// cannot read them. Not search: its rate limit is 30 calls a minute and
/// its index lags. Inline review comments on a diff are not read.
fn events(
    gh: &GitHub,
    root: &Path,
    login: &str,
    since: Option<&str>,
) -> anyhow::Result<Vec<Event>> {
    if !safe_login(login) {
        anyhow::bail!("bad bot login {login:?}");
    }
    let mut out = Vec::new();
    let issues: Value = json(&gh.gh(
        root,
        &[
            "api",
            &format!("repos/{{owner}}/{{repo}}/issues?assignee={login}&state=open&per_page=100"),
        ],
    )?)?;
    for i in issues.as_array().into_iter().flatten() {
        // Assigning updates the issue: older ones were seen before.
        if since.is_some_and(|s| super::before(&str_of(&i["updated_at"]), s)) {
            continue;
        }
        let n = i["number"].as_u64().unwrap_or(0);
        let evs: Value = json(&gh.gh(
            root,
            &[
                "api",
                &format!("repos/{{owner}}/{{repo}}/issues/{n}/events?per_page=100"),
            ],
        )?)?;
        let last = evs.as_array().into_iter().flatten().rev().find(|e| {
            e["event"] == "assigned"
                && e["assignee"]["login"]
                    .as_str()
                    .is_some_and(|l| l.eq_ignore_ascii_case(login))
        });
        let Some(e) = last else { continue };
        out.push(Event {
            id: format!("gh-assign:{}", str_of(&e["id"])),
            kind: EventKind::Assigned,
            number: n,
            pr: i.get("pull_request").is_some_and(|p| !p.is_null()),
            author: str_of(&e["actor"]["login"]),
            body: String::new(),
            url: str_of(&i["html_url"]),
            created: str_of(&e["created_at"]),
        });
    }
    // At most 100 comments a poll: plenty at one poll a minute. `since`
    // filters on updated_at, not created_at: an edited older comment comes
    // back (its id dedupes it unless it is new to the bot). When more than
    // 100 arrive between two polls, the rest are never handled: the caller
    // moves the cursor to the poll's start regardless.
    let path = match since {
        Some(s) => format!(
            "repos/{{owner}}/{{repo}}/issues/comments?since={s}&sort=created&direction=asc&per_page=100"
        ),
        None => "repos/{owner}/{repo}/issues/comments?sort=created&direction=desc&per_page=30".into(),
    };
    let comments: Value = json(&gh.gh(root, &["api", &path])?)?;
    let mut list: Vec<&Value> = comments.as_array().into_iter().flatten().collect();
    if since.is_none() {
        list.reverse();
    }
    for c in list {
        let body = str_of(&c["body"]);
        if !mentions(&body, login) {
            continue;
        }
        let url = str_of(&c["html_url"]);
        let number = str_of(&c["issue_url"])
            .rsplit('/')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        out.push(Event {
            id: format!("gh-comment:{}", str_of(&c["id"])),
            kind: EventKind::Mention,
            number,
            pr: url.contains("/pull/"),
            author: str_of(&c["user"]["login"]),
            body,
            url,
            created: str_of(&c["created_at"]),
        });
    }
    out.sort_by(|a, b| a.created.cmp(&b.created));
    Ok(out)
}

fn json(out: &str) -> anyhow::Result<Value> {
    serde_json::from_str(out.trim()).context("parse gh api reply")
}

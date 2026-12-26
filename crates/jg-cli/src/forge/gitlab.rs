//! GitLab through the glab CLI. Reads go through `glab api`, whose `:id`
//! placeholder glab fills with the current project (from the git remote).
//! Writes use `glab issue note` and `glab issue close`.
//!
//! Mapping to [`super::Run`] and [`super::Job`]: a pipeline is a run named
//! `pipeline`; its status maps to `completed` with conclusion `success`,
//! `failure`, `cancelled`, `skipped` or `manual`, else to itself (running,
//! pending …). A job has one step, its stage. Write access is access level
//! 30 (Developer) or more.
use super::{
    check_cli, fetch_into, last_url, run_cli as run, safe_login, str_of, Author, Cli, Comment,
    Event, EventKind, Forge, Issue, Job, Kind, Pr, PrMeta, PrState, Run, Step,
};
use anyhow::Context;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// The `name` of every GitLab run (pipelines have no workflow name).
pub const PIPELINE: &str = "pipeline";
/// Developer: the lowest GitLab access level that may push.
pub const DEVELOPER: i64 = 30;

/// glab at a path (`glab` on PATH by default).
#[derive(Debug, Clone)]
pub struct GitLab {
    cli: Cli,
}

impl GitLab {
    /// Run as `cli` (its own variables, e.g. the bot's config dir).
    pub fn with(cli: Cli) -> GitLab {
        GitLab { cli }
    }

    fn glab(&self, root: &Path, args: &[&str]) -> anyhow::Result<String> {
        run(&self.cli, root, args)
    }

    fn api(&self, root: &Path, path: &str) -> anyhow::Result<Value> {
        let out = self.glab(root, &["api", path])?;
        serde_json::from_str(out.trim()).with_context(|| format!("parse glab api {path}"))
    }
}

/// A pipeline status as (status, conclusion).
pub fn pipeline_state(status: &str) -> (String, String) {
    let done = |c: &str| ("completed".to_string(), c.to_string());
    match status {
        "success" => done("success"),
        "failed" => done("failure"),
        "canceled" | "cancelled" => done("cancelled"),
        "skipped" => done("skipped"),
        "manual" => done("manual"),
        other => (other.to_string(), String::new()),
    }
}

/// A pipeline as a run.
pub fn pipeline_run(v: &Value) -> Run {
    let (status, conclusion) = pipeline_state(v["status"].as_str().unwrap_or(""));
    Run {
        database_id: v["id"].as_u64().unwrap_or(0),
        name: PIPELINE.into(),
        workflow_name: PIPELINE.into(),
        status,
        conclusion,
        head_branch: str_of(&v["ref"]),
        url: str_of(&v["web_url"]),
    }
}

/// A pipeline job as a job with one step (its stage).
pub fn pipeline_job(v: &Value) -> Job {
    let (_, conclusion) = pipeline_state(v["status"].as_str().unwrap_or(""));
    let stage = v["stage"].as_str().unwrap_or("script").to_string();
    Job {
        id: v["id"].as_u64().unwrap_or(0),
        name: str_of(&v["name"]),
        conclusion: conclusion.clone(),
        steps: vec![Step {
            name: stage,
            conclusion,
        }],
    }
}

/// A job trace as lines: color codes, `\r` overwrites and GitLab's
/// `section_start:`/`section_end:` markers removed.
pub fn clean_trace(trace: &str) -> String {
    trace
        .lines()
        .map(|l| {
            let l = l.rsplit('\r').find(|s| !s.trim().is_empty()).unwrap_or("");
            let l = crate::ci::clean_line(l);
            strip_sections(&l)
        })
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn strip_sections(l: &str) -> String {
    let mut out = l.to_string();
    for marker in ["section_start:", "section_end:"] {
        while let Some(i) = out.find(marker) {
            // section_start:1700000000:step_script[collapsed=true]
            let rest = &out[i + marker.len()..];
            let end = rest
                .find(char::is_whitespace)
                .map(|e| i + marker.len() + e)
                .unwrap_or(out.len());
            out.replace_range(i..end, "");
        }
    }
    out.trim_start().to_string()
}

/// `label:a label:b is:closed assignee:x author:y words` as GitLab issue
/// API parameters. Default state `opened`.
pub fn issue_params(query: &str, limit: usize) -> String {
    let mut labels = Vec::new();
    let mut state = "opened";
    let mut words = Vec::new();
    let mut extra = Vec::new();
    for tok in query.split_whitespace() {
        match tok.split_once(':') {
            Some(("label", v)) => labels.push(v.to_string()),
            Some(("is" | "state", "open" | "opened")) => state = "opened",
            Some(("is" | "state", "closed")) => state = "closed",
            Some(("is" | "state", "all")) => state = "all",
            Some(("assignee", v)) => extra.push(format!("assignee_username={}", enc(v))),
            Some(("author", v)) => extra.push(format!("author_username={}", enc(v))),
            _ => words.push(tok.to_string()),
        }
    }
    let mut p = vec![
        format!("state={state}"),
        format!("per_page={}", limit.clamp(1, 100)),
    ];
    if !labels.is_empty() {
        p.push(format!("labels={}", enc(&labels.join(","))));
    }
    if !words.is_empty() {
        p.push(format!("search={}", enc(&words.join(" "))));
    }
    p.extend(extra);
    p.join("&")
}

/// Percent-encode a query value.
pub(crate) fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b',') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// The issue number (iid) at the end of a GitLab issue URL.
pub fn issue_iid(url: &str) -> Option<String> {
    let last = url.trim_end_matches('/').rsplit('/').next()?;
    let n = last.split(['#', '?']).next()?;
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then(|| n.to_string())
}

fn current_branch(root: &Path) -> Option<String> {
    let o = std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(root)
        .output()
        .ok()?;
    let b = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !b.is_empty() && b != "HEAD").then_some(b)
}

/// The command of GitLab job `job` in `.gitlab-ci.yml`: its
/// `before_script` and `script` lines joined with `&&`, when every line is
/// one plain command without `$` variables.
pub fn ci_command(root: &Path, job: &str) -> Option<String> {
    let src = std::fs::read_to_string(root.join(".gitlab-ci.yml")).ok()?;
    let doc: serde_yaml::Value = serde_yaml::from_str(&src).ok()?;
    // `test 1/3` (parallel) → `test`.
    let base = match job.rsplit_once(' ') {
        Some((b, n)) if n.contains('/') && n.chars().all(|c| c.is_ascii_digit() || c == '/') => b,
        _ => job,
    };
    let spec = doc.get(job).or_else(|| doc.get(base))?;
    let mut lines = Vec::new();
    for key in ["before_script", "script"] {
        match spec.get(key) {
            None => {}
            Some(serde_yaml::Value::String(s)) => lines.push(s.clone()),
            Some(serde_yaml::Value::Sequence(seq)) => {
                for l in seq {
                    lines.push(l.as_str()?.to_string());
                }
            }
            Some(_) => return None,
        }
    }
    if lines.is_empty()
        || lines
            .iter()
            .any(|l| l.contains('\n') || l.contains('$') || l.trim().is_empty())
    {
        return None;
    }
    Some(
        lines
            .iter()
            .map(|l| l.trim())
            .collect::<Vec<_>>()
            .join(" && "),
    )
}

impl Forge for GitLab {
    fn kind(&self) -> Kind {
        Kind::Gitlab
    }

    fn check(&self, root: &Path) -> Result<(), String> {
        check_cli(&self.cli, root, "glab")
    }

    fn runs(&self, root: &Path, sha: &str) -> anyhow::Result<Vec<Run>> {
        let v = self.api(
            root,
            &format!("projects/:id/pipelines?sha={}&per_page=50", enc(sha)),
        )?;
        Ok(v.as_array()
            .map(|a| a.iter().map(pipeline_run).collect())
            .unwrap_or_default())
    }

    fn jobs(&self, root: &Path, r: &Run) -> anyhow::Result<Vec<Job>> {
        let v = self.api(
            root,
            &format!("projects/:id/pipelines/{}/jobs?per_page=100", r.database_id),
        )?;
        Ok(v.as_array()
            .map(|a| a.iter().map(pipeline_job).collect())
            .unwrap_or_default())
    }

    fn failed_logs(&self, root: &Path, _r: &Run, jobs: &[&Job]) -> HashMap<String, String> {
        jobs.iter()
            .filter_map(|j| {
                let t = self
                    .glab(root, &["api", &format!("projects/:id/jobs/{}/trace", j.id)])
                    .ok()?;
                let t = clean_trace(&t);
                (!t.is_empty()).then(|| (j.name.clone(), t))
            })
            .collect()
    }

    fn job_command(&self, root: &Path, _r: &Run, job: &Job) -> Option<String> {
        ci_command(root, &job.name)
    }

    fn review(&self, root: &Path) -> anyhow::Result<Option<Pr>> {
        let Some(branch) = current_branch(root) else {
            return Ok(None);
        };
        let mrs = self.api(
            root,
            &format!(
                "projects/:id/merge_requests?state=opened&source_branch={}",
                enc(&branch)
            ),
        )?;
        let Some(mr) = mrs.as_array().and_then(|a| a.first()) else {
            return Ok(None);
        };
        let iid = mr["iid"].as_u64().unwrap_or(0);
        let url = str_of(&mr["web_url"]);
        let notes = self.api(
            root,
            &format!("projects/:id/merge_requests/{iid}/notes?sort=asc&per_page=100"),
        )?;
        let comments = notes
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|n| !n["system"].as_bool().unwrap_or(false))
                    .map(|n| Comment {
                        id: str_of(&n["id"]),
                        author: Some(Author {
                            login: str_of(&n["author"]["username"]),
                        }),
                        body: str_of(&n["body"]),
                        url: format!("{url}#note_{}", str_of(&n["id"])),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Some(Pr {
            number: iid,
            url,
            head_ref_oid: str_of(&mr["sha"]),
            comments,
        }))
    }

    fn issues(&self, root: &Path, query: &str, limit: usize) -> anyhow::Result<Vec<Issue>> {
        let v = self
            .api(
                root,
                &format!("projects/:id/issues?{}", issue_params(query, limit)),
            )
            .context("glab api issues (install the GitLab CLI and run `glab auth login`)")?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .map(|i| Issue {
                        number: i["iid"].as_u64().unwrap_or(0),
                        title: str_of(&i["title"]),
                        body: str_of(&i["description"]),
                        url: str_of(&i["web_url"]),
                        author: Some(Author {
                            login: str_of(&i["author"]["username"]),
                        }),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn comment(&self, root: &Path, url: &str, body: &str) -> anyhow::Result<()> {
        let iid = issue_iid(url).with_context(|| format!("no issue number in {url}"))?;
        self.glab(root, &["issue", "note", &iid, "-m", body])
            .map(drop)
    }

    fn close(&self, root: &Path, url: &str) -> anyhow::Result<()> {
        let iid = issue_iid(url).with_context(|| format!("no issue number in {url}"))?;
        self.glab(root, &["issue", "close", &iid]).map(drop)
    }

    fn can_write(&self, root: &Path, login: &str) -> bool {
        if !safe_login(login) {
            return false;
        }
        let Ok(users) = self.api(root, &format!("users?username={}", enc(login))) else {
            return false;
        };
        let Some(uid) = users
            .as_array()
            .and_then(|a| a.iter().find(|u| u["username"].as_str() == Some(login)))
            .and_then(|u| u["id"].as_u64())
        else {
            return false;
        };
        self.api(root, &format!("projects/:id/members/all/{uid}"))
            .ok()
            .and_then(|m| m["access_level"].as_i64())
            .is_some_and(|l| l >= DEVELOPER)
    }

    fn events(&self, root: &Path, login: &str, since: Option<&str>) -> anyhow::Result<Vec<Event>> {
        events(self, root, login, since)
    }

    fn reply(&self, root: &Path, number: u64, pr: bool, body: &str) -> anyhow::Result<()> {
        let n = number.to_string();
        let what = if pr { "mr" } else { "issue" };
        self.glab(root, &[what, "note", &n, "-m", body]).map(drop)
    }

    fn create_pr(
        &self,
        root: &Path,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> anyhow::Result<String> {
        let out = self.glab(
            root,
            &[
                "mr",
                "create",
                "--source-branch",
                head,
                "--target-branch",
                base,
                "--title",
                title,
                "--description",
                body,
                "--yes",
            ],
        )?;
        last_url(&out).with_context(|| format!("no URL in glab mr create output: {}", out.trim()))
    }

    fn review_comment(&self, root: &Path, number: u64, body: &str) -> anyhow::Result<()> {
        self.reply(root, number, true, body)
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
            &format!("refs/merge-requests/{number}/head"),
            &helper,
        )
    }

    fn pr_meta(&self, root: &Path, number: u64) -> anyhow::Result<PrMeta> {
        Ok(mr_meta(&self.api(
            root,
            &format!("projects/:id/merge_requests/{number}"),
        )?))
    }

    fn pr_diff(&self, root: &Path, number: u64) -> anyhow::Result<String> {
        self.glab(root, &["mr", "diff", &number.to_string(), "--raw"])
    }

    fn pr_state(&self, root: &Path, number: u64) -> anyhow::Result<PrState> {
        mr_state(&self.api(root, &format!("projects/:id/merge_requests/{number}"))?)
    }
}

/// A merge request's [`PrState`]: `opened` and `locked` (merging right
/// now) are open.
pub fn mr_state(v: &Value) -> anyhow::Result<PrState> {
    match v["state"].as_str() {
        Some("opened" | "locked") => Ok(PrState::Open),
        Some("merged") => Ok(PrState::Merged),
        Some("closed") => Ok(PrState::Closed),
        other => anyhow::bail!("unknown merge request state {other:?}"),
    }
}

/// A merge request (`projects/:id/merge_requests/N`) as [`PrMeta`]: a
/// source project other than the target one (or none) is a fork.
pub fn mr_meta(v: &Value) -> PrMeta {
    let fork = match (
        v["source_project_id"].as_u64(),
        v["target_project_id"].as_u64(),
    ) {
        (Some(s), Some(t)) => s != t,
        _ => true,
    };
    PrMeta {
        author: v["author"]["username"].as_str().unwrap_or("").to_string(),
        fork,
        title: v["title"].as_str().unwrap_or("").to_string(),
    }
}

/// Events for the bot. Assignments come from `issues?assignee_username=`
/// plus each issue's system notes (`assigned to @login`, for who assigned
/// it); mentions from the bot's own to-do list (`todos?project_id=`),
/// since GitLab has no project-wide notes feed. To-dos stay pending: the
/// bot never marks them done, and dedupes by id.
fn events(
    gl: &GitLab,
    root: &Path,
    login: &str,
    since: Option<&str>,
) -> anyhow::Result<Vec<Event>> {
    if !safe_login(login) {
        anyhow::bail!("bad bot login {login:?}");
    }
    let mut out = Vec::new();
    let mut q = format!(
        "projects/:id/issues?assignee_username={}&state=opened&per_page=100",
        enc(login)
    );
    if let Some(s) = since {
        q.push_str(&format!("&updated_after={}", enc(s)));
    }
    let issues = gl.api(root, &q)?;
    for i in issues.as_array().into_iter().flatten() {
        let iid = i["iid"].as_u64().unwrap_or(0);
        let notes = gl.api(
            root,
            &format!("projects/:id/issues/{iid}/notes?sort=desc&per_page=100"),
        )?;
        let note = notes.as_array().into_iter().flatten().find(|n| {
            let b = str_of(&n["body"]);
            n["system"].as_bool().unwrap_or(false)
                && b.to_lowercase().starts_with("assigned to")
                && super::mentions(&b, login)
        });
        let Some(n) = note else { continue };
        out.push(Event {
            id: format!("gl-assign:{}", str_of(&n["id"])),
            kind: EventKind::Assigned,
            number: iid,
            pr: false,
            author: str_of(&n["author"]["username"]),
            body: String::new(),
            url: str_of(&i["web_url"]),
            created: str_of(&n["created_at"]),
        });
    }
    let project = gl.api(root, "projects/:id")?;
    let pid = project["id"]
        .as_u64()
        .context("glab api projects/:id: no project id")?;
    let todos = gl.api(root, &format!("todos?project_id={pid}&per_page=100"))?;
    for t in todos.as_array().into_iter().flatten() {
        let action = t["action_name"].as_str().unwrap_or("");
        if !matches!(action, "mentioned" | "directly_addressed") {
            continue;
        }
        let created = str_of(&t["created_at"]);
        if since.is_some_and(|s| super::before(&created, s)) {
            continue;
        }
        let body = str_of(&t["body"]);
        if !super::mentions(&body, login) {
            continue;
        }
        out.push(Event {
            id: format!("gl-todo:{}", str_of(&t["id"])),
            kind: EventKind::Mention,
            number: t["target"]["iid"].as_u64().unwrap_or(0),
            pr: t["target_type"] == "MergeRequest",
            author: str_of(&t["author"]["username"]),
            body,
            url: str_of(&t["target_url"]),
            created,
        });
    }
    out.sort_by(|a, b| a.created.cmp(&b.created));
    Ok(out)
}

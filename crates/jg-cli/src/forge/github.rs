//! GitHub through the gh CLI. Every call runs from the project root, so gh
//! finds the repository from its git remote.
use super::{check_cli, run, safe_login, Forge, Issue, Job, Kind, Pr, Run};
use anyhow::Context;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// gh at a path (`gh` on PATH by default).
#[derive(Debug, Clone)]
pub struct GitHub {
    bin: PathBuf,
}

impl GitHub {
    pub fn at(bin: impl Into<PathBuf>) -> GitHub {
        GitHub { bin: bin.into() }
    }

    fn gh(&self, root: &Path, args: &[&str]) -> anyhow::Result<String> {
        run(&self.bin, root, args)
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
        check_cli(&self.bin, root, "gh")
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
}

/// Does a GitHub collaborator permission reply grant write or more?
pub fn write_permission(reply: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(reply.trim()) else {
        return false;
    };
    let ok = |k: &str| matches!(v[k].as_str(), Some("admin" | "maintain" | "write"));
    ok("permission") || ok("role_name")
}

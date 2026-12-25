//! The gh CLI, as `crate::ci` uses it. Every call runs from the project
//! root, so gh finds the repository from its git remote.
use anyhow::{bail, Context};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A gh binary: `gh` on PATH, or a fixed path (tests).
#[derive(Debug, Clone)]
pub struct Gh {
    bin: PathBuf,
}

impl Default for Gh {
    fn default() -> Self {
        Gh {
            bin: PathBuf::from("gh"),
        }
    }
}

/// One workflow run (`gh run list --json`).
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

/// One job of a run (`gh run view ID --json jobs`).
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Job {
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

#[derive(Deserialize)]
struct Jobs {
    #[serde(default)]
    jobs: Vec<Job>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Author {
    #[serde(default)]
    pub login: String,
}

/// A pull request comment (`gh pr view --json comments`).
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

/// The branch's open pull request.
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

impl Gh {
    /// A gh at `bin` (tests use a fake).
    #[cfg(test)]
    pub fn at(bin: impl Into<PathBuf>) -> Gh {
        Gh { bin: bin.into() }
    }

    fn run(&self, root: &Path, args: &[&str]) -> anyhow::Result<String> {
        let out = Command::new(&self.bin)
            .args(args)
            .current_dir(root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .output()
            .with_context(|| format!("run gh {}", args.join(" ")))?;
        if !out.status.success() {
            bail!(
                "gh {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Why the feature cannot run, or `Ok` when gh is installed and logged in.
    pub fn check(&self, root: &Path) -> Result<(), String> {
        match Command::new(&self.bin)
            .arg("--version")
            .current_dir(root)
            .output()
        {
            Err(_) => return Err("gh is not installed (not found on PATH)".into()),
            Ok(o) if !o.status.success() => return Err("gh --version failed".into()),
            Ok(_) => {}
        }
        match Command::new(&self.bin)
            .args(["auth", "status"])
            .current_dir(root)
            .env("GH_PROMPT_DISABLED", "1")
            .output()
        {
            Ok(o) if o.status.success() => Ok(()),
            _ => Err("gh is not logged in (gh auth status failed)".into()),
        }
    }

    /// The runs for commit `sha`.
    pub fn runs(&self, root: &Path, sha: &str) -> anyhow::Result<Vec<Run>> {
        let out = self.run(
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

    /// The jobs of run `id`, with their steps.
    pub fn jobs(&self, root: &Path, id: u64) -> anyhow::Result<Vec<Job>> {
        let out = self.run(root, &["run", "view", &id.to_string(), "--json", "jobs"])?;
        let j: Jobs = serde_json::from_str(out.trim()).context("parse gh run view --json jobs")?;
        Ok(j.jobs)
    }

    /// The failed steps' logs of run `id` (`job<TAB>step<TAB>line`).
    pub fn log_failed(&self, root: &Path, id: u64) -> anyhow::Result<String> {
        self.run(root, &["run", "view", &id.to_string(), "--log-failed"])
    }

    /// Has `login` write, maintain or admin permission on the repository?
    /// A failed lookup is false.
    pub fn can_write(&self, root: &Path, login: &str) -> bool {
        crate::github::can_write(root, &self.bin.to_string_lossy(), login)
    }

    /// The current branch's pull request, if there is one.
    pub fn pr(&self, root: &Path) -> anyhow::Result<Option<Pr>> {
        match self.run(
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
}

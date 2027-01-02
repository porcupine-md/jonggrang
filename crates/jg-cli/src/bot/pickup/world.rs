//! The real [`World`] of the pickup: the forge read with the bot's own
//! login (`crate::bot::bot_cli`), `jonggrang branch` / `jonggrang down` for
//! the branch teams, and git push over HTTPS with the bot's credential
//! helper, so the user's own SSH key or login never pushes for the bot.
use super::{git, progress_of, Progress, World};
use crate::forge::{self, Kind};
use crate::issues::{self, data};
use anyhow::Context;
use jg_view::issues::Detail;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Real;

fn repo_of(root: &Path) -> PathBuf {
    crate::clone::main_repo(root).unwrap_or_else(|_| root.to_path_buf())
}

fn json(out: &str, what: &str) -> anyhow::Result<Value> {
    serde_json::from_str(out.trim()).with_context(|| format!("parse {what}"))
}

impl World for Real {
    fn issue(&self, root: &Path, n: u64) -> anyhow::Result<Detail> {
        let kind = forge::detect(root);
        let cli = crate::bot::bot_cli(kind)?;
        let num = n.to_string();
        match kind {
            Kind::Github => {
                let out = forge::run_cli(
                    &cli,
                    root,
                    &[
                        "issue",
                        "view",
                        &num,
                        "--json",
                        "number,title,body,url,author,createdAt,state,labels,assignees",
                    ],
                )?;
                Ok(data::gh_detail(&json(&out, "gh issue view")?))
            }
            Kind::Gitlab => {
                let out =
                    forge::run_cli(&cli, root, &["api", &format!("projects/:id/issues/{n}")])?;
                Ok(data::gl_detail(
                    &json(&out, "glab api issue")?,
                    &Value::Array(vec![]),
                ))
            }
        }
    }

    fn start(&self, root: &Path, branch: &str, goal: &str) -> anyhow::Result<PathBuf> {
        let repo = repo_of(root);
        let out = Command::new(crate::files::self_exe())
            .arg("--root")
            .arg(&repo)
            .args(["branch", branch, "--no-interactive"])
            .current_dir(&repo)
            .stdin(Stdio::null())
            .output()
            .context("run jonggrang branch")?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let tail: Vec<&str> = err.lines().rev().take(3).collect();
            anyhow::bail!(
                "jonggrang branch {branch} failed: {}",
                tail.into_iter().rev().collect::<Vec<_>>().join(" ")
            );
        }
        let wt = crate::clone::list(&repo)?
            .into_iter()
            .find(|c| c.branch == branch)
            .map(|c| c.path)
            .with_context(|| format!("branch {branch} has no worktree after `jonggrang branch`"))?;
        let bp = crate::project::open(&wt).context("open the branch team's project")?;
        let (lead, _) = crate::link::post_message(&bp, "human", "lead", goal, "issue")?;
        if let Some(h) = crate::link::candi_at(&bp.root) {
            let _ = crate::link::deliver_pending(&h, &bp, &lead);
        }
        Ok(wt)
    }

    fn progress(&self, dir: &Path, now: i64) -> Progress {
        progress_of(dir, now)
    }

    fn stop(&self, dir: &Path) -> anyhow::Result<()> {
        git(
            Command::new(crate::files::self_exe())
                .arg("--root")
                .arg(dir)
                .args(["down", "--yes"])
                .current_dir(dir),
            "jonggrang down",
        )
    }

    fn push(&self, dir: &Path, branch: &str) -> anyhow::Result<()> {
        let kind = forge::detect(dir);
        let cli = crate::bot::bot_cli(kind)?;
        let origin = Command::new("git")
            .args(["remote", "get-url", "origin"])
            .current_dir(dir)
            .output()
            .context("git remote get-url origin")?;
        let origin = String::from_utf8_lossy(&origin.stdout).trim().to_string();
        let url = https_url(&origin)
            .with_context(|| format!("origin {origin:?} has no HTTPS form to push with"))?;
        let helper = format!(
            "!{} auth git-credential",
            crate::orchestrate::sh_quote(&cli.bin.to_string_lossy())
        );
        let mut c = Command::new("git");
        for k in &cli.remove {
            c.env_remove(k);
        }
        c.envs(cli.env.iter().map(|(k, v)| (k, v)));
        c.env("GIT_TERMINAL_PROMPT", "0")
            .args(["-c", "credential.helper="])
            .args(["-c", &format!("credential.helper={helper}")])
            .args(["push", &url, &format!("HEAD:refs/heads/{branch}")])
            .current_dir(dir);
        git(&mut c, "git push")
    }

    fn base(&self, root: &Path, branch: &str) -> String {
        if let Some(b) = crate::clone::review_base(&repo_of(root), branch) {
            return b;
        }
        Command::new("git")
            .args(["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
            .current_dir(repo_of(root))
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .and_then(|s| s.strip_prefix("origin/").map(String::from))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "main".into())
    }

    fn picked_elsewhere(&self, root: &Path, n: u64) -> Option<String> {
        issues::picked_map(root).remove(&n)
    }

    fn trust_all(&self, root: &Path) -> bool {
        crate::team::Team::load_or_default(&repo_of(root))
            .ok()
            .is_some_and(|t| t.github.trust_issue_lines)
    }
}

/// The HTTPS form of a git remote URL (`git@h:o/r.git`,
/// `ssh://git@h:22/o/r.git`, `https://user@h/o/r.git` → `https://h/o/r.git`),
/// so the push goes through the credential helper, not an SSH key.
pub fn https_url(url: &str) -> Option<String> {
    let (host, path) = if let Some(rest) = url.strip_prefix("https://") {
        rest.split_once('/')?
    } else if let Some(rest) = url.strip_prefix("ssh://") {
        rest.split_once('/')?
    } else if let Some((h, p)) = url.split_once(':') {
        if h.contains('/') {
            return None;
        }
        (h, p)
    } else {
        return None;
    };
    let host = host.rsplit('@').next()?;
    let host = if url.starts_with("ssh://") {
        host.split(':').next()?
    } else {
        host
    };
    let path = path.trim_start_matches('/');
    (!host.is_empty() && !path.is_empty()).then(|| format!("https://{host}/{path}"))
}

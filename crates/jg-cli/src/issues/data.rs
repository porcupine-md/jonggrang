//! Issue data for the Issues tab from the forge CLI: GitHub through `gh`,
//! GitLab through `glab api` (whose `:id` glab fills with the current
//! project). The trait in `crate::forge` covers what CI reactions and
//! issue import need; the extra calls of the Issues tab (all open issues
//! with labels and people, one issue with its comments, assign, open a
//! pull or merge request) live here, beside their parsers.
use crate::forge::{run, str_of, Kind};
use anyhow::Context;
use jg_view::issues::{parse_time, Comment, Detail, Row};
use serde_json::Value;
use std::path::Path;

/// The CLI binary for `kind` (on PATH).
fn bin(kind: Kind) -> std::path::PathBuf {
    std::path::PathBuf::from(kind.cli())
}

fn json(out: &str, what: &str) -> anyhow::Result<Value> {
    serde_json::from_str(out.trim()).with_context(|| format!("parse {what}"))
}

/// `[{"name": x}]` or `["x"]` as names.
fn names(v: &Value, key: &str) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|x| match x {
            Value::String(s) => s.clone(),
            o => str_of(&o[key]),
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// The repository's open issues, newest first.
pub fn list(kind: Kind, root: &Path, limit: usize) -> anyhow::Result<Vec<Row>> {
    let limit = limit.clamp(1, 1000).to_string();
    match kind {
        Kind::Github => {
            let out = run(
                &bin(kind),
                root,
                &[
                    "issue",
                    "list",
                    "--state",
                    "open",
                    "--limit",
                    &limit,
                    "--json",
                    "number,title,labels,assignees,author,createdAt,comments,url",
                ],
            )?;
            Ok(gh_rows(&json(&out, "gh issue list")?))
        }
        Kind::Gitlab => {
            let path =
                format!("projects/:id/issues?state=opened&order_by=created_at&per_page={limit}");
            let out = run(&bin(kind), root, &["api", &path])?;
            Ok(gl_rows(&json(&out, "glab api issues")?))
        }
    }
}

/// Rows of `gh issue list --json …`.
pub fn gh_rows(v: &Value) -> Vec<Row> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|i| Row {
            number: i["number"].as_u64().unwrap_or(0),
            title: str_of(&i["title"]),
            labels: names(&i["labels"], "name"),
            assignees: names(&i["assignees"], "login"),
            author: str_of(&i["author"]["login"]),
            created_at: parse_time(i["createdAt"].as_str().unwrap_or("")),
            comments: match &i["comments"] {
                Value::Array(a) => a.len(),
                Value::Number(n) => n.as_u64().unwrap_or(0) as usize,
                Value::Object(o) => {
                    o.get("totalCount").and_then(Value::as_u64).unwrap_or(0) as usize
                }
                _ => 0,
            },
            url: str_of(&i["url"]),
            picked: None,
        })
        .filter(|r| r.number > 0)
        .collect()
}

/// Rows of `glab api projects/:id/issues`.
pub fn gl_rows(v: &Value) -> Vec<Row> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|i| Row {
            number: i["iid"].as_u64().unwrap_or(0),
            title: str_of(&i["title"]),
            labels: names(&i["labels"], "name"),
            assignees: names(&i["assignees"], "username"),
            author: str_of(&i["author"]["username"]),
            created_at: parse_time(i["created_at"].as_str().unwrap_or("")),
            comments: i["user_notes_count"].as_u64().unwrap_or(0) as usize,
            url: str_of(&i["web_url"]),
            picked: None,
        })
        .filter(|r| r.number > 0)
        .collect()
}

/// Issue `n` with its comments.
pub fn show(kind: Kind, root: &Path, n: u64) -> anyhow::Result<Detail> {
    let num = n.to_string();
    match kind {
        Kind::Github => {
            let out = run(
                &bin(kind),
                root,
                &[
                    "issue",
                    "view",
                    &num,
                    "--json",
                    "number,title,body,url,author,createdAt,state,labels,assignees,comments",
                ],
            )?;
            Ok(gh_detail(&json(&out, "gh issue view")?))
        }
        Kind::Gitlab => {
            let issue = run(
                &bin(kind),
                root,
                &["api", &format!("projects/:id/issues/{n}")],
            )?;
            let notes = run(
                &bin(kind),
                root,
                &[
                    "api",
                    &format!(
                        "projects/:id/issues/{n}/notes?sort=asc&order_by=created_at&per_page=100"
                    ),
                ],
            )?;
            Ok(gl_detail(
                &json(&issue, "glab api issue")?,
                &json(&notes, "glab api notes")?,
            ))
        }
    }
}

/// `gh issue view --json …`.
pub fn gh_detail(i: &Value) -> Detail {
    Detail {
        number: i["number"].as_u64().unwrap_or(0),
        title: str_of(&i["title"]),
        body: str_of(&i["body"]),
        url: str_of(&i["url"]),
        author: str_of(&i["author"]["login"]),
        created_at: parse_time(i["createdAt"].as_str().unwrap_or("")),
        state: str_of(&i["state"]).to_lowercase(),
        labels: names(&i["labels"], "name"),
        assignees: names(&i["assignees"], "login"),
        comments: i["comments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| Comment {
                author: str_of(&c["author"]["login"]),
                body: str_of(&c["body"]),
                created_at: parse_time(c["createdAt"].as_str().unwrap_or("")),
            })
            .collect(),
        picked: None,
    }
}

/// `glab api projects/:id/issues/N` and its notes (system notes left out).
pub fn gl_detail(i: &Value, notes: &Value) -> Detail {
    let state = match i["state"].as_str().unwrap_or("") {
        "opened" => "open".to_string(),
        s => s.to_string(),
    };
    Detail {
        number: i["iid"].as_u64().unwrap_or(0),
        title: str_of(&i["title"]),
        body: str_of(&i["description"]),
        url: str_of(&i["web_url"]),
        author: str_of(&i["author"]["username"]),
        created_at: parse_time(i["created_at"].as_str().unwrap_or("")),
        state,
        labels: names(&i["labels"], "name"),
        assignees: names(&i["assignees"], "username"),
        comments: notes
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| !c["system"].as_bool().unwrap_or(false))
            .map(|c| Comment {
                author: str_of(&c["author"]["username"]),
                body: str_of(&c["body"]),
                created_at: parse_time(c["created_at"].as_str().unwrap_or("")),
            })
            .collect(),
        picked: None,
    }
}

/// Assign issue `n` to the logged-in user.
pub fn assign_me(kind: Kind, root: &Path, n: u64) -> anyhow::Result<()> {
    let num = n.to_string();
    match kind {
        Kind::Github => {
            run(
                &bin(kind),
                root,
                &["issue", "edit", &num, "--add-assignee", "@me"],
            )?;
        }
        Kind::Gitlab => {
            let me = json(&run(&bin(kind), root, &["api", "user"])?, "glab api user")?;
            let id = me["id"].as_u64().context("glab api user: no id")?;
            run(
                &bin(kind),
                root,
                &[
                    "api",
                    "-X",
                    "PUT",
                    &format!("projects/:id/issues/{n}"),
                    "-f",
                    &format!("assignee_ids[]={id}"),
                ],
            )?;
        }
    }
    Ok(())
}

/// Open a pull (GitHub) or merge (GitLab) request from `branch` into `base`
/// (none: the project's default branch), run in the branch's worktree `dir`.
/// Returns its URL. Never merges.
pub fn open_review(
    kind: Kind,
    dir: &Path,
    branch: &str,
    base: Option<&str>,
    title: &str,
    body: &str,
) -> anyhow::Result<String> {
    match kind {
        Kind::Github => {
            let mut args = vec!["pr", "create", "--head", branch];
            if let Some(b) = base {
                args.extend(["--base", b]);
            }
            args.extend(["--title", title, "--body", body]);
            let out = run(&bin(kind), dir, &args)?;
            out.lines()
                .rev()
                .map(str::trim)
                .find(|l| l.starts_with("http"))
                .map(String::from)
                .context("gh pr create printed no URL")
        }
        Kind::Gitlab => {
            let target = match base {
                Some(b) => b.to_string(),
                None => {
                    let p = json(
                        &run(&bin(kind), dir, &["api", "projects/:id"])?,
                        "glab api project",
                    )?;
                    p["default_branch"].as_str().unwrap_or("main").to_string()
                }
            };
            let out = run(
                &bin(kind),
                dir,
                &[
                    "api",
                    "-X",
                    "POST",
                    "projects/:id/merge_requests",
                    "-f",
                    &format!("source_branch={branch}"),
                    "-f",
                    &format!("target_branch={target}"),
                    "-f",
                    &format!("title={title}"),
                    "-f",
                    &format!("description={body}"),
                ],
            )?;
            let mr = json(&out, "glab api merge_requests")?;
            mr["web_url"]
                .as_str()
                .map(String::from)
                .context("glab api merge_requests: no web_url")
        }
    }
}

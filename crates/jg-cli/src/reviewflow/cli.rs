//! `jonggrang review next|approve|reject|list`: the review flow from the
//! command line. The same code path and authority rules as the team MCP
//! tools `review_*` (`jg_mcp::tools_review`): a reviewer agent
//! (`--agent` / `$JG_AGENT` with role reviewer) works its lane; the lead,
//! and the human at the terminal (no agent), approve or reject the whole
//! task; anyone else is refused. `list` is read-only and open to all.
use crate::project::Project;
use anyhow::{anyhow, Context};
use clap::Subcommand;
use jg_mcp::tools_review as rv;
use jg_proto::Ledger;

#[derive(Subcommand)]
pub enum ReviewCmd {
    /// The next review: a reviewer claims one (task, lane) of its focus (its
    /// existing claim if it has one); the lead or the human gets the oldest
    /// task awaiting approval, unclaimed. Prints the task and `jonggrang
    /// diff tN` to see its change.
    Next {
        #[command(flatten)]
        who: crate::AgentArg,
    },
    /// Approve a task awaiting approval: a reviewer its lane, the lead or
    /// the human every lane at once (the task becomes done).
    Approve {
        /// Task id, e.g. t3.
        task: String,
        /// Review lane (reviewers only; must be its focus). Default: its focus.
        #[arg(long)]
        lane: Option<String>,
        /// Remark recorded with the approval.
        #[arg(long)]
        note: Option<String>,
        #[command(flatten)]
        who: crate::AgentArg,
    },
    /// Reject a task awaiting approval: it is queued again for its previous
    /// assignee with the reason as its note, and that agent gets a message.
    Reject {
        /// Task id, e.g. t3.
        task: String,
        /// What is wrong and what must change.
        #[arg(long)]
        reason: String,
        /// Review lane (reviewers only; must be its focus). Default: its focus.
        #[arg(long)]
        lane: Option<String>,
        #[command(flatten)]
        who: crate::AgentArg,
    },
    /// Tasks awaiting approval, oldest first, with their review lanes.
    List,
}

/// The authority of `--agent`, else `env_agent` (`$JG_AGENT`); neither:
/// the human, as lead.
fn authority(
    l: &dyn Ledger,
    agent: Option<String>,
    env_agent: Option<&str>,
    action: &str,
) -> anyhow::Result<rv::Reviewer> {
    let who = agent
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| env_agent.map(str::to_string));
    let Some(who) = who else {
        return rv::authority(None, None, action).map_err(|e| anyhow!(e));
    };
    let id = l
        .resolve_agent(&who)?
        .with_context(|| format!("no agent {who:?} in this project"))?;
    let role = l.get_agent(&id)?.role;
    rv::authority(Some(&id), Some(role), action).map_err(|e| anyhow!(e))
}

pub fn run(p: &Project, c: ReviewCmd, json: bool) -> anyhow::Result<i32> {
    let env_agent = crate::project::agent_opt(None);
    run_with(
        &p.ledger,
        &p.inbox,
        env_agent.as_deref(),
        c,
        json,
        &mut std::io::stdout(),
    )
}

/// [`run`] against any ledger and inbox, with `env_agent` for
/// `$JG_AGENT`, writing to `out` (tests).
pub fn run_with(
    l: &dyn Ledger,
    inbox: &dyn jg_proto::Inbox,
    env_agent: Option<&str>,
    c: ReviewCmd,
    json: bool,
    out: &mut dyn std::io::Write,
) -> anyhow::Result<i32> {
    match c {
        ReviewCmd::Next { who } => {
            let who = authority(l, who.agent, env_agent, "review next")?;
            let n = rv::next(l, &who).map_err(|e| anyhow!(e))?;
            if json {
                writeln!(out, "{}", rv::next_json(l, n.as_ref()))?;
                return Ok(0);
            }
            match n {
                None => writeln!(out, "No task is awaiting approval in your lane.")?,
                Some(n) => {
                    let t = &n.task;
                    let what = match &n.lane {
                        Some(lane) => format!("Claimed review of task {} (lane {lane})", t.id),
                        None => format!("Oldest task awaiting approval: {} (not claimed)", t.id),
                    };
                    writeln!(out, "{what}: {}", t.title)?;
                    writeln!(
                        out,
                        "See its change: {}. Then: jonggrang review approve {id} | jonggrang review reject {id} --reason ...",
                        rv::diff_cmd(&t.id),
                        id = t.id
                    )?;
                }
            }
        }
        ReviewCmd::Approve {
            task,
            lane,
            note,
            who,
        } => {
            let who = authority(l, who.agent, env_agent, "review approve")?;
            let a = rv::approve(l, &who, &task, lane.as_deref(), note.as_deref())
                .map_err(|e| anyhow!(e))?;
            if json {
                writeln!(out, "{}", rv::approved_json(&a))?;
            } else {
                writeln!(out, "{}", rv::approved_text(&a))?;
            }
        }
        ReviewCmd::Reject {
            task,
            reason,
            lane,
            who,
        } => {
            let who = authority(l, who.agent, env_agent, "review reject")?;
            let r = rv::reject(l, inbox, &who, &task, lane.as_deref(), &reason)
                .map_err(|e| anyhow!(e))?;
            if json {
                writeln!(out, "{}", rv::rejected_json(l, &r))?;
            } else {
                writeln!(out, "{}", rv::rejected_text(&r))?;
            }
        }
        ReviewCmd::List => {
            let tasks = rv::awaiting(l).map_err(|e| anyhow!(e))?;
            if json {
                writeln!(out, "{}", serde_json::json!({ "tasks": tasks }))?;
                return Ok(0);
            }
            if tasks.is_empty() {
                writeln!(out, "No task is awaiting approval.")?;
            }
            for t in &tasks {
                let lanes: Vec<String> = t["lanes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| {
                        let state = if s["approved"].as_bool() == Some(true) {
                            "approved"
                        } else if s["reviewer"].is_string() {
                            "claimed"
                        } else {
                            "open"
                        };
                        match s["reviewer"].as_str() {
                            Some(r) => {
                                format!("{} {state} ({r})", s["lane"].as_str().unwrap_or(""))
                            }
                            None => format!("{} {state}", s["lane"].as_str().unwrap_or("")),
                        }
                    })
                    .collect();
                writeln!(
                    out,
                    "{}  {}  [{}]{}",
                    t["task"].as_str().unwrap_or(""),
                    t["title"].as_str().unwrap_or(""),
                    t["assignee"].as_str().unwrap_or("-"),
                    if lanes.is_empty() {
                        String::new()
                    } else {
                        format!("  lanes: {}", lanes.join(", "))
                    }
                )?;
            }
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jg_proto::*;
    use serde_json::Value;

    struct Fx {
        _d: tempfile::TempDir,
        p: Project,
    }

    fn agent(id: &str, role: Role) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: id.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: crate::style::now(),
        }
    }

    /// Worker `w1` (its `t1` and `t2` await approval), reviewer `r1`, lead `lead`.
    fn fx() -> Fx {
        let d = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(d.path()).unwrap();
        for (id, role) in [
            ("w1", Role::Worker),
            ("r1", Role::Reviewer),
            ("lead", Role::Lead),
        ] {
            p.ledger.register_agent(agent(id, role)).unwrap();
        }
        for id in ["t1", "t2"] {
            p.ledger
                .add_task(NewTask {
                    id: Some(id.into()),
                    title: format!("task {id}"),
                    goal: String::new(),
                    role: Role::Worker,
                    paths: vec![],
                    deps: vec![],
                    agent: None,
                    profile: None,
                    graph: None,
                    accept: None,
                    preview: None,
                    reviews: None,
                })
                .unwrap();
            let t = p.ledger.next_task("w1").unwrap().unwrap();
            assert_eq!(t.id, id);
            p.ledger
                .set_status(id, TaskStatus::Approval, Some("abc123"))
                .unwrap();
        }
        Fx { _d: d, p }
    }

    fn who(a: Option<&str>) -> crate::AgentArg {
        crate::AgentArg {
            agent: a.map(str::to_string),
        }
    }

    /// Run `c` with `--json`: the parsed output, or the error text.
    fn run_json(f: &Fx, c: ReviewCmd) -> std::result::Result<Value, String> {
        let mut out = Vec::new();
        run_with(&f.p.ledger, &f.p.inbox, None, c, true, &mut out).map_err(|e| format!("{e:#}"))?;
        Ok(serde_json::from_slice(&out).unwrap())
    }

    #[test]
    fn list_shows_tasks_awaiting_approval() {
        let f = fx();
        let v = run_json(&f, ReviewCmd::List).unwrap();
        let ids: Vec<&str> = v["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["task"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["t1", "t2"]);
        assert_eq!(v["tasks"][0]["assignee"], "w1");
        assert_eq!(v["tasks"][0]["commit"], "abc123");
        // Human-readable too.
        let mut out = Vec::new();
        run_with(
            &f.p.ledger,
            &f.p.inbox,
            None,
            ReviewCmd::List,
            false,
            &mut out,
        )
        .unwrap();
        assert!(String::from_utf8(out)
            .unwrap()
            .contains("t1  task t1  [w1]"));
    }

    #[test]
    fn next_for_a_reviewer_claims_and_for_the_human_does_not() {
        let f = fx();
        let v = run_json(
            &f,
            ReviewCmd::Next {
                who: who(Some("r1")),
            },
        )
        .unwrap();
        assert_eq!(v["task"]["id"], "t1");
        assert_eq!(v["lane"], DEFAULT_LANE);
        assert_eq!(v["claimed"], true);
        assert_eq!(v["diff"], "jonggrang diff t1");
        assert_eq!(f.p.ledger.review_claims().unwrap().len(), 1);
        let v = run_json(&f, ReviewCmd::Next { who: who(None) }).unwrap();
        assert!(v["task"]["id"].is_string(), "{v}");
        assert_eq!(v["claimed"], false);
        assert_eq!(v["lane"], Value::Null);
        assert_eq!(f.p.ledger.review_claims().unwrap().len(), 1);
    }

    #[test]
    fn approve_as_reviewer_and_as_the_human() {
        let f = fx();
        let v = run_json(
            &f,
            ReviewCmd::Approve {
                task: "t1".into(),
                lane: None,
                note: Some("clean".into()),
                who: who(Some("r1")),
            },
        )
        .unwrap();
        assert_eq!(v["task"], "t1");
        assert_eq!(v["status"], "done");
        let v = run_json(
            &f,
            ReviewCmd::Approve {
                task: "t2".into(),
                lane: None,
                note: None,
                who: who(None),
            },
        )
        .unwrap();
        assert_eq!(
            (v["status"].as_str(), v["lane"].as_str()),
            (Some("done"), Some("all"))
        );
        // Not awaiting approval any more.
        let e = run_json(
            &f,
            ReviewCmd::Approve {
                task: "t2".into(),
                lane: None,
                note: None,
                who: who(None),
            },
        )
        .unwrap_err();
        assert!(e.contains("not awaiting approval"), "{e}");
    }

    #[test]
    fn reject_requeues_and_tells_the_assignee() {
        let f = fx();
        let v = run_json(
            &f,
            ReviewCmd::Reject {
                task: "t1".into(),
                reason: "tests miss the error path".into(),
                lane: None,
                who: who(Some("lead")),
            },
        )
        .unwrap();
        assert_eq!(v["status"], "queued");
        assert_eq!(v["assignee"], "w1");
        assert_eq!(v["told"], "w1");
        let t = f.p.ledger.get_task("t1").unwrap();
        assert!(t.note.unwrap().contains("tests miss the error path"));
        let msgs = f.p.inbox.unread("w1").unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].from, "lead");
        assert!(msgs[0].body.contains("Review rejected task t1"));
        // A blank reason is refused.
        let e = run_json(
            &f,
            ReviewCmd::Reject {
                task: "t2".into(),
                reason: " ".into(),
                lane: None,
                who: who(None),
            },
        )
        .unwrap_err();
        assert!(e.contains("reason"), "{e}");
    }

    #[test]
    fn workers_and_unknown_agents_are_refused() {
        let f = fx();
        for c in [
            ReviewCmd::Next {
                who: who(Some("w1")),
            },
            ReviewCmd::Approve {
                task: "t1".into(),
                lane: None,
                note: None,
                who: who(Some("w1")),
            },
            ReviewCmd::Reject {
                task: "t1".into(),
                reason: "no".into(),
                lane: None,
                who: who(Some("w1")),
            },
        ] {
            let e = run_json(&f, c).unwrap_err();
            assert!(e.contains("only reviewers or the lead"), "{e}");
        }
        let e = run_json(
            &f,
            ReviewCmd::Next {
                who: who(Some("nobody")),
            },
        )
        .unwrap_err();
        assert!(e.contains("no agent"), "{e}");
        assert_eq!(
            f.p.ledger.get_task("t1").unwrap().status,
            TaskStatus::Approval
        );
        // The lead approves whole tasks: a lane is refused.
        let e = run_json(
            &f,
            ReviewCmd::Approve {
                task: "t1".into(),
                lane: Some("code".into()),
                note: None,
                who: who(Some("lead")),
            },
        )
        .unwrap_err();
        assert!(e.contains("omit the lane"), "{e}");
    }
}

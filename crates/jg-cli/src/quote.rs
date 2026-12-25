//! `jonggrang link quote`: send text the user selected in a pane to the lead,
//! with where it came from (the agent, its role and task, the tab, the time).
//! candi's "Send to lead…" runs it; the lead's playbook says how to answer.
use crate::link::{candi_at, deliver_pending, post_message};
use crate::project::Project;
use jg_proto::{AgentInfo, Ledger};
use serde_json::json;

/// The tag on the first line of every message that points the lead at
/// text: a quote from a pane, or a diff review comment.
pub const QUOTE_TAG: &str = "[quote]";

#[derive(clap::Args, Debug, Clone)]
pub struct QuoteArgs {
    /// Recipient: `lead` (the team's lead) or an agent name.
    #[arg(long, default_value = "lead")]
    pub to: String,
    /// The candi pane the text was selected in.
    #[arg(long, value_name = "PANE_ID")]
    pub pane: String,
    /// The selected rows, e.g. `12-15` (shown with the source).
    #[arg(long, value_name = "A-B")]
    pub lines: Option<String>,
    /// What the user says about the text (may be empty).
    #[arg(long, value_name = "TEXT")]
    pub comment: Option<String>,
    /// The quoted text; read from stdin when left out.
    #[arg(long, value_name = "TEXT")]
    pub text: Option<String>,
}

/// The agent a pane belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSource {
    pub name: String,
    pub role: String,
    pub harness: String,
    /// The task it holds now: id and title.
    pub task: Option<(String, String)>,
    /// Its pane is closed (the agent is gone).
    pub gone: bool,
}

/// Where quoted text came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub pane: String,
    pub tab: Option<String>,
    pub agent: Option<AgentSource>,
}

/// The agent whose pane is `pane` (the most recently seen one, when an old
/// row still names the pane).
pub fn pane_agent<'a>(agents: &'a [AgentInfo], pane: &str) -> Option<&'a AgentInfo> {
    agents
        .iter()
        .filter(|a| a.pane_id.as_deref() == Some(pane))
        .max_by_key(|a| a.last_seen)
}

/// Resolve the source of `pane`: `task_of` gives an agent id's current task,
/// `alive` whether the pane still exists (None: candi not reachable).
pub fn resolve(
    agents: &[AgentInfo],
    pane: &str,
    tab: Option<String>,
    alive: Option<bool>,
    task_of: impl Fn(&str) -> Option<(String, String)>,
) -> Source {
    let agent = pane_agent(agents, pane).map(|a| AgentSource {
        name: a.name.clone(),
        role: a.role.as_str().to_string(),
        harness: a.kind.clone(),
        task: task_of(&a.id),
        gone: alive == Some(false),
    });
    Source {
        pane: pane.to_string(),
        tab,
        agent,
    }
}

/// `[quote] from worker-2 (worker, task t4: Add the API)`, or
/// `[quote] from team pane p3` for a pane that is not an agent.
pub fn header(s: &Source) -> String {
    match &s.agent {
        Some(a) => {
            let task = match &a.task {
                Some((id, title)) => format!("task {id}: {title}"),
                None => "no task".into(),
            };
            let gone = if a.gone { ", gone" } else { "" };
            format!("{QUOTE_TAG} from {} ({}, {task}{gone})", a.name, a.role)
        }
        None => match &s.tab {
            Some(t) => format!("{QUOTE_TAG} from {t} pane {}", s.pane),
            None => format!("{QUOTE_TAG} from pane {}", s.pane),
        },
    }
}

/// A fence longer than any backtick run in `text`.
pub fn fence(text: &str) -> String {
    let mut run = 0;
    let mut best = 0;
    for c in text.chars() {
        if c == '`' {
            run += 1;
            best = best.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat((best + 1).max(3))
}

/// The whole message: the header, a detail line (harness, tab, pane, rows,
/// time), the text in a fenced block, then the comment.
pub fn format(
    s: &Source,
    lines: Option<&str>,
    text: &str,
    comment: Option<&str>,
    time: &str,
) -> String {
    let mut detail = vec![];
    if let Some(a) = &s.agent {
        detail.push(a.harness.clone());
    }
    if let Some(t) = &s.tab {
        detail.push(format!("tab {t}"));
    }
    detail.push(format!("pane {}", s.pane));
    if let Some(l) = lines.filter(|l| !l.trim().is_empty()) {
        detail.push(format!("lines {}", l.trim()));
    }
    detail.push(time.to_string());
    let text = text.trim_end_matches(['\n', '\r']);
    let f = fence(text);
    let mut out = format!("{}\n{}\n{f}\n{text}\n{f}\n", header(s), detail.join(" · "));
    if let Some(c) = comment.map(str::trim).filter(|c| !c.is_empty()) {
        out.push('\n');
        out.push_str(c);
        out.push('\n');
    }
    out
}

/// Who may quote `pane`: a human (no agent) any pane; an agent only its own.
pub fn check_caller(
    caller: Option<&AgentInfo>,
    caller_named: bool,
    caller_pane: Option<&str>,
    pane: &str,
) -> anyhow::Result<()> {
    if !caller_named {
        return Ok(());
    }
    let own = caller.and_then(|a| a.pane_id.as_deref()) == Some(pane) || caller_pane == Some(pane);
    if !own {
        anyhow::bail!(
            "agents may only quote their own pane; the user selects text to quote others"
        );
    }
    Ok(())
}

/// The tab label of `pane` and whether it exists, from candi.
fn pane_place(p: &Project, pane: &str) -> (Option<String>, Option<bool>) {
    let Some(h) = candi_at(&p.root) else {
        return (None, None);
    };
    match h.call("pane.get", json!({ "pane_id": pane })) {
        Ok(v) => {
            let tab = v["pane"]["tab_id"].as_str().and_then(|tid| {
                h.tab_list(v["pane"]["workspace_id"].as_str())
                    .ok()?
                    .into_iter()
                    .find(|t| t.tab_id == tid)
                    .map(|t| t.label)
            });
            (tab, Some(true))
        }
        Err(_) => (None, h.pane_exists(pane).ok()),
    }
}

pub fn run(p: &Project, a: QuoteArgs, json_out: bool) -> anyhow::Result<i32> {
    let caller = crate::identity::resolve(&p.root, None, false);
    let agents = p.ledger.list_agents()?;
    let caller_row = caller.agent.as_deref().and_then(|n| {
        let id = jg_proto::canon_agent(&p.ledger, n);
        agents.iter().find(|x| x.id == id)
    });
    check_caller(
        caller_row,
        caller.agent.is_some(),
        caller.pane.as_deref(),
        &a.pane,
    )?;
    let text = match a.text {
        Some(t) => t,
        None => std::io::read_to_string(std::io::stdin())?,
    };
    if text.trim().is_empty() {
        anyhow::bail!("nothing to quote: the selection is empty");
    }
    let (tab, alive) = pane_place(p, &a.pane);
    let src = resolve(&agents, &a.pane, tab, alive, |id| {
        p.ledger
            .current_task(id)
            .ok()
            .flatten()
            .map(|t| (t.id, t.title))
    });
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let body = format(
        &src,
        a.lines.as_deref(),
        &text,
        a.comment.as_deref(),
        &crate::report::fmt_time(now),
    );
    let from = caller.agent.clone().unwrap_or_else(|| "human".into());
    let (to_id, msg_id) = post_message(p, &from, &a.to, &body, "quote")?;
    let delivered =
        candi_at(&p.root).is_some_and(|h| deliver_pending(&h, p, &to_id).unwrap_or(false));
    let name = p.ledger.get_agent(&to_id).map_or(to_id.clone(), |a| a.name);
    let to = if Some(&name) == crate::link::lead_name(p).as_ref() {
        format!("lead ({name})")
    } else {
        name
    };
    if json_out {
        crate::task::print_json(
            &json!({"message_id": msg_id, "to": to_id, "delivered": delivered, "header": header(&src)}),
        );
    } else if delivered {
        println!("sent to {to}\n{}", header(&src));
    } else {
        println!("sent to {to}, queued until it is idle\n{}", header(&src));
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jg_proto::Role;

    fn agent(id: &str, role: Role, pane: Option<&str>, seen: i64) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: format!("{id}-name"),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: pane.map(Into::into),
            status: "working".into(),
            context_used: None,
            last_seen: seen,
        }
    }

    fn agents() -> Vec<AgentInfo> {
        vec![
            agent("lead", Role::Lead, Some("p1"), 5),
            agent("w1", Role::Worker, Some("p2"), 5),
            agent("old", Role::Worker, Some("p3"), 1),
            agent("rv", Role::Reviewer, Some("p3"), 9),
        ]
    }

    fn task_of(id: &str) -> Option<(String, String)> {
        (id == "w1").then(|| ("t4".into(), "Add the API".into()))
    }

    #[test]
    fn an_agent_pane_names_the_agent_role_and_task() {
        let s = resolve(&agents(), "p2", Some("team".into()), Some(true), task_of);
        assert_eq!(
            header(&s),
            "[quote] from w1-name (worker, task t4: Add the API)"
        );
        let m = format(
            &s,
            Some("3-4"),
            "error: x\n",
            Some(" why? "),
            "2026-12-25 10:00:00Z",
        );
        assert_eq!(
            m,
            "[quote] from w1-name (worker, task t4: Add the API)\n\
             claude · tab team · pane p2 · lines 3-4 · 2026-12-25 10:00:00Z\n\
             ```\nerror: x\n```\n\nwhy?\n"
        );
    }

    #[test]
    fn the_reviewer_wins_over_an_older_row_on_the_same_pane() {
        let s = resolve(&agents(), "p3", None, Some(true), task_of);
        assert_eq!(header(&s), "[quote] from rv-name (reviewer, no task)");
    }

    #[test]
    fn a_plain_pane_and_a_gone_agent() {
        let s = resolve(&agents(), "p9", Some("git".into()), Some(true), task_of);
        assert_eq!(header(&s), "[quote] from git pane p9");
        let s = resolve(&agents(), "p9", None, None, task_of);
        assert_eq!(header(&s), "[quote] from pane p9");
        let s = resolve(&agents(), "p2", None, Some(false), task_of);
        assert_eq!(
            header(&s),
            "[quote] from w1-name (worker, task t4: Add the API, gone)"
        );
        // No comment: the message ends with the fence.
        assert!(format(&s, None, "x", Some("  "), "t").ends_with("```\nx\n```\n"));
    }

    #[test]
    fn text_with_backticks_gets_a_longer_fence() {
        assert_eq!(fence("plain"), "```");
        assert_eq!(fence("a ```rust b"), "````");
    }

    #[test]
    fn humans_quote_any_pane_agents_only_their_own() {
        let a = agents();
        assert!(check_caller(None, false, None, "p2").is_ok());
        assert!(check_caller(Some(&a[1]), true, None, "p2").is_ok());
        assert!(check_caller(None, true, Some("p2"), "p2").is_ok());
        let e = check_caller(Some(&a[1]), true, Some("p2"), "p1").unwrap_err();
        assert!(e.to_string().contains("own pane"), "{e}");
        assert!(check_caller(None, true, None, "p1").is_err());
    }
}

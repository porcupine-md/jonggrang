//! `jonggrang peer offers|accept|refuse`: task offers from peers to this
//! project (docs/peers.md "Phase 2: tasks across servers"). The offers live
//! in the project ledger (`jg_core::peertask`, rows `dir = 'in'`); accepting
//! one adds a normal local task whose gate runs here under `sh -c`, so a
//! human or the local lead decides (`peer_tasks: auto` in jonggrang.yaml
//! skips the question, in `jg_link::peer`).

use std::io::IsTerminal;
use std::path::Path;

use anyhow::{bail, Result};
use jg_core::peertask::PeerTask;
use jg_core::SqliteLedger;
use serde_json::{json, Value};

use super::PeerCmd;
use crate::tunnel::print;

/// Runs the task-offer subcommands; any other command comes back as `Err`.
pub(super) fn run(cmd: PeerCmd, json: bool) -> Result<std::result::Result<i32, PeerCmd>> {
    let root = || crate::project::resolve_root(None);
    let code = match cmd {
        PeerCmd::Offers { all } => {
            let rows = offers(&root(), all)?;
            let v = json!(rows.iter().map(offer_json).collect::<Vec<_>>());
            print(json, &v, || offers_text(&rows));
            0
        }
        PeerCmd::Accept { offer, yes } => {
            let by = decider()?;
            let root = root();
            if !yes {
                let pt = ledger(&root)?.peer_offer_find(&offer)?;
                if !confirm(&pt)? {
                    bail!("not accepted");
                }
            }
            let (pt, task) = accept(&root, &offer, &by)?;
            let v = json!({"offer": offer_json(&pt), "task": task.id});
            print(json, &v, || {
                format!(
                    "accepted {}/{}: queued here as task {} (gate: {})",
                    pt.peer_name,
                    pt.task_id,
                    task.id,
                    pt.offer.accept.as_deref().unwrap_or("none")
                )
            });
            0
        }
        PeerCmd::Refuse { offer, reason } => {
            let by = decider()?;
            let pt = refuse(&root(), &offer, &by, &reason)?;
            let v = offer_json(&pt);
            print(json, &v, || {
                format!(
                    "refused {}/{} ({}); the peer is told",
                    pt.peer_name, pt.task_id, pt.reason
                )
            });
            0
        }
        other => return Ok(Err(other)),
    };
    Ok(Ok(code))
}

fn ledger(root: &Path) -> Result<SqliteLedger> {
    Ok(crate::project::open(root)?.ledger)
}

/// Who decides: the user in their terminal, or the project's lead. Workers
/// may not accept work (and its gate) from another server.
fn decider() -> Result<String> {
    decider_with(
        std::env::var("JG_AGENT").ok().as_deref(),
        std::env::var("JG_ROLE").ok().as_deref(),
    )
}

fn decider_with(agent: Option<&str>, role: Option<&str>) -> Result<String> {
    match agent.filter(|a| !a.is_empty()) {
        None => Ok("user".into()),
        Some(a) if role == Some("lead") => Ok(a.to_string()),
        Some(a) => bail!(
            "a task offer from a peer is accepted or refused by the user or the lead; \
             agent {a} (role {}) may not (tell the lead)",
            role.unwrap_or("unknown")
        ),
    }
}

/// Offers waiting here (`all`: every offer, newest first).
pub fn offers(root: &Path, all: bool) -> Result<Vec<PeerTask>> {
    Ok(ledger(root)?
        .peer_tasks(Some("in"))?
        .into_iter()
        .filter(|t| all || t.status == "offered")
        .collect())
}

pub fn accept(root: &Path, query: &str, by: &str) -> Result<(PeerTask, jg_proto::Task)> {
    Ok(ledger(root)?.peer_task_accept(query, by)?)
}

pub fn refuse(root: &Path, query: &str, by: &str, reason: &str) -> Result<PeerTask> {
    Ok(ledger(root)?.peer_task_refuse(query, by, reason)?)
}

fn offer_json(t: &PeerTask) -> Value {
    json!({
        "offer": format!("{}/{}", t.peer_name, t.task_id),
        "peer": t.peer_name,
        "from": format!("{}@{}", t.by, t.peer_name),
        "id": t.task_id,
        "title": t.offer.title,
        "goal": t.offer.goal,
        "paths": t.offer.paths,
        "accept": t.offer.accept,
        "status": t.status,
        "reason": t.reason,
        "task": t.local_id,
    })
}

fn offers_text(rows: &[PeerTask]) -> String {
    if rows.is_empty() {
        return "no task offers from peers".into();
    }
    rows.iter()
        .map(|t| {
            let mut s = format!(
                "{}/{}  {}  from {}@{}: {}\n    gate (runs here): {}\n    paths: {}",
                t.peer_name,
                t.task_id,
                t.status,
                t.by,
                t.peer_name,
                t.offer.title,
                t.offer.accept.as_deref().unwrap_or("(none)"),
                t.offer.paths.join(", ")
            );
            if !t.local_id.is_empty() {
                s.push_str(&format!("\n    local task: {}", t.local_id));
            }
            if !t.reason.is_empty() {
                s.push_str(&format!("\n    reason: {}", t.reason));
            }
            s
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Shows the offer and its gate and asks; refuses without a terminal.
fn confirm(t: &PeerTask) -> Result<bool> {
    use std::io::{BufRead, Write};
    if !std::io::stdin().is_terminal() {
        bail!(
            "accepting {}/{} runs its gate here; confirm in a terminal or pass --yes",
            t.peer_name,
            t.task_id
        );
    }
    eprintln!("{}", offers_text(std::slice::from_ref(t)));
    if !t.offer.goal.is_empty() {
        eprintln!("    goal: {}", t.offer.goal);
    }
    eprint!("Accept it as a task here (its gate runs under sh -c)? [y/N] ");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(crate::tunnel::approve::parse_yes(&line).0)
}

#[cfg(all(test, unix))]
#[path = "tasks_test.rs"]
mod tasks_test;

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn peer_offers_are_decided_by_the_user_or_the_lead() {
        assert_eq!(decider_with(None, None).unwrap(), "user");
        assert_eq!(decider_with(Some(""), None).unwrap(), "user");
        assert_eq!(decider_with(Some("a1"), Some("lead")).unwrap(), "a1");
        let e = decider_with(Some("a3"), Some("worker")).unwrap_err();
        assert!(e.to_string().contains("may not"), "{e}");
    }
}

//! The board's prompt-queue round (docs/agents.md "Prompt queue"): deliver
//! the head of each agent's queue (jg_core::promptq) once the agent is
//! idle, settle prompts a dead board left half-typed, and drop the queues of
//! removed agents with a note to each sender.
use crate::engine::JONGGRANG;
use crate::project::Project;
use jg_core::agentstate::AgentState;
use jg_core::promptq::{self, QueuedPrompt};
use jg_proto::*;
use jg_runtime::{is_ready_status, Candi, Readiness};
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;

/// A prompt still `delivering` this long after its claim was left by a
/// board that died while typing it (a live board types in well under this).
pub const RECOVER_AFTER_SECS: i64 = 60;

/// Pause between the interrupting esc and the typed prompt.
const INTERRUPT_PAUSE: Duration = Duration::from_millis(300);

/// One round. `agents`: the registered agents the board may prompt now
/// (kickoff done); `live`: their terminal status, updated to `working` for
/// an agent that was just prompted. Returns lines for the board's log.
pub fn tick(
    p: &Project,
    h: &Candi,
    agents: &[AgentInfo],
    live: &mut HashMap<String, String>,
) -> Vec<String> {
    let mut log = Vec::new();
    match p.ledger.prompt_recover(RECOVER_AFTER_SECS) {
        Ok(r) => log.extend(r.iter().map(|q| {
            format!(
                "prompt #{} to {} was being typed when the board stopped: not sent again",
                q.id,
                shown(agents, &q.agent)
            )
        })),
        Err(e) => log.push(format!("prompt queue: {e}")),
    }
    match p.ledger.prompt_drop_removed() {
        Ok(d) => {
            for q in d {
                tell_sender(p, &q);
                log.push(format!(
                    "dropped queued prompt #{} to removed agent {}",
                    q.id, q.agent
                ));
            }
        }
        Err(e) => log.push(format!("prompt queue: {e}")),
    }
    for a in agents.iter().filter(|a| a.status != "gone") {
        let head = match p.ledger.prompt_head(&a.id) {
            Ok(Some(q)) => q,
            Ok(None) => continue,
            Err(e) => {
                log.push(format!("prompt queue of {}: {e}", a.name));
                continue;
            }
        };
        let state = p.ledger.agent_state(&a.id).ok().flatten();
        let ready = live.get(&a.id).is_some_and(|s| is_ready_status(s));
        let last = p.ledger.prompt_last_delivered(&a.id).ok().flatten();
        if !promptq::due(&head, state.as_ref(), ready, last, crate::style::now()) {
            continue;
        }
        let answering = state.is_some_and(|s| s.state == AgentState::NeedsInput);
        match deliver(p, h, a, &head, answering) {
            Ok(Some(via)) => {
                live.insert(a.id.clone(), "working".into());
                log.push(format!(
                    "delivered queued prompt #{} to {} ({via})",
                    head.id, a.name
                ));
            }
            Ok(None) => {}
            Err(e) => log.push(format!(
                "queued prompt #{} to {} not delivered (retrying): {e:#}",
                head.id, a.name
            )),
        }
    }
    log
}

/// Claim `q`, type it into `a`'s pane and mark it delivered. `Ok(None)`:
/// not typed and still queued (no pane, not ready, or claimed elsewhere).
fn deliver(
    p: &Project,
    h: &Candi,
    a: &AgentInfo,
    q: &QueuedPrompt,
    answering: bool,
) -> anyhow::Result<Option<&'static str>> {
    let Some(pane) = a.pane_id.as_deref().filter(|x| !x.is_empty()) else {
        return Ok(None);
    };
    if !p.ledger.prompt_claim(q.id)? {
        return Ok(None);
    }
    match type_prompt(h, pane, q, answering) {
        Ok(Some(via)) => {
            p.ledger.prompt_delivered(q.id, via)?;
            Ok(Some(via))
        }
        Ok(None) => {
            p.ledger.prompt_release(q.id, "agent not ready")?;
            Ok(None)
        }
        Err(e) => {
            p.ledger.prompt_release(q.id, &format!("{e:#}"))?;
            Err(e)
        }
    }
}

/// Type `q` the way agent_prompt does: `agent.prompt` once candi says the
/// agent waits at its prompt, raw input into a stuck launch. An answer to a
/// question, or a send-now prompt, is typed as input (the agent is not
/// "ready" then); send-now with interrupt presses esc first.
fn type_prompt(
    h: &Candi,
    pane: &str,
    q: &QueuedPrompt,
    answering: bool,
) -> anyhow::Result<Option<&'static str>> {
    if q.now && q.interrupt {
        h.call("pane.send_keys", json!({"pane_id": pane, "keys": ["esc"]}))?;
        std::thread::sleep(INTERRUPT_PAUSE);
    }
    match h.readiness(pane)? {
        Readiness::Ready => {
            h.prompt(pane, &q.body)?;
            Ok(Some("agent.prompt"))
        }
        Readiness::Starting(_) if q.now || (answering && q.answer) => {
            h.run_in_pane(pane, &q.body)?;
            Ok(Some("typed"))
        }
        Readiness::Starting(_) if h.launch_stuck(pane) => {
            h.run_in_pane(pane, &q.body)?;
            Ok(Some("typed (launch pending)"))
        }
        Readiness::Starting(_) => Ok(None),
    }
}

/// Tell the sender (when it is an agent) that its queued prompt was dropped.
fn tell_sender(p: &Project, q: &QueuedPrompt) {
    let Ok(to) = p.ledger.get_agent(&q.sender) else {
        return;
    };
    let body = format!(
        "Your queued prompt #{} to agent {} was dropped: the agent was removed before it \
         went idle. Prompt: {}",
        q.id,
        q.agent,
        promptq::preview(&q.body)
    );
    let _ = p.inbox.send(JONGGRANG, &to.id, &body);
}

fn shown(agents: &[AgentInfo], id: &str) -> String {
    agents
        .iter()
        .find(|a| a.id == id)
        .map(|a| a.name.clone())
        .unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
mod tests;

//! Who a jonggrang process acts for, shared by `jonggrang mcp` and
//! `jonggrang pane` (THREAT-MODEL W2).
//!
//! The nearest ancestor process that runs as an agent (its `JG_AGENT` and
//! `JG_ROOT` fixed at its exec) wins over this process's own `JG_AGENT` /
//! `--agent`: an agent cannot become another one by setting them in a
//! command. The own env names the agent only when no ancestor runs as one
//! (a human's shell, a script, a test). The role is never taken from
//! `JG_ROLE`: it is the resolved agent's ledger row.
use crate::pane::{ancestor_context, ancestor_context_any};
use jg_proto::{Ledger, Role};
use std::path::{Path, PathBuf};

/// The resolved caller.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Caller {
    /// The agent as named (id, name or alias); None: nobody (a human).
    pub agent: Option<String>,
    /// The candi pane the process runs in (the ancestor's, else own).
    pub pane: Option<String>,
    /// The project: `root`, or the ancestor's `JG_ROOT` when it came from
    /// an ancestor of any project.
    pub root: PathBuf,
    /// The agent came from an ancestor process.
    pub from_ancestor: bool,
    /// Own `--agent` / `JG_AGENT` that the ancestor overrode.
    pub env_agent: Option<String>,
}

fn nonempty(k: &str) -> Option<String> {
    std::env::var(k)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Resolve the caller of this process for the project at `root`. `flag` is
/// an explicit `--agent`; `any_project`: with no agent ancestor of `root`
/// and no `JG_ROOT`, take the nearest agent ancestor of any project and its
/// root (an MCP server a harness started with a stripped env, elsewhere).
pub(crate) fn resolve(root: &Path, flag: Option<String>, any_project: bool) -> Caller {
    let mut anc = ancestor_context(root);
    let mut root = root.to_path_buf();
    if any_project
        && anc.agent.is_none()
        && nonempty("JG_ROOT").is_none()
        && crate::project::resolve_root(None) == root
    {
        anc = ancestor_context_any();
        if let Some(r) = anc.root.clone().filter(|_| anc.agent.is_some()) {
            root = r;
        }
    }
    let own = flag
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| nonempty("JG_AGENT"));
    caller_from(anc.agent, anc.pane, own, nonempty("CANDI_PANE_ID"), root)
}

/// The rule, without the process lookups.
fn caller_from(
    anc_agent: Option<String>,
    anc_pane: Option<String>,
    own: Option<String>,
    own_pane: Option<String>,
    root: PathBuf,
) -> Caller {
    let pane = anc_pane.or(own_pane);
    match anc_agent {
        Some(a) => Caller {
            env_agent: own.filter(|o| *o != a),
            agent: Some(a),
            pane,
            root,
            from_ancestor: true,
        },
        None => Caller {
            agent: own,
            pane,
            root,
            from_ancestor: false,
            env_agent: None,
        },
    }
}

impl Caller {
    /// The agent's role from its ledger row (None without a row).
    pub(crate) fn role(&self, ledger: &dyn Ledger) -> Option<Role> {
        ledger
            .get_agent(self.agent.as_deref()?)
            .ok()
            .map(|a| a.role)
    }

    /// When the own `JG_AGENT` / `--agent` named another agent than the
    /// ancestor (by ledger id, else by name): record `identity.mismatch`
    /// and warn. `via` is the command (`mcp`, `pane`).
    pub(crate) fn report_mismatch(&self, ledger: &dyn Ledger, via: &str) -> bool {
        let (Some(env), Some(anc)) = (self.env_agent.as_deref(), self.agent.as_deref()) else {
            return false;
        };
        let id = |x: &str| {
            ledger
                .get_agent(x)
                .map(|a| a.id)
                .unwrap_or_else(|_| x.to_string())
        };
        let (env_id, anc_id) = (id(env), id(anc));
        if env_id == anc_id {
            return false;
        }
        let _ = ledger.emit(
            "identity.mismatch",
            None,
            Some(&anc_id),
            serde_json::json!({ "via": via, "env": env, "ancestor": anc, "used": anc_id }),
        );
        eprintln!(
            "jonggrang {via}: JG_AGENT={env} ignored: this runs under agent {anc}, which is \
             who it acts for"
        );
        true
    }
}

/// The lead-only rule, without the process and ledger lookups. Refused:
/// an agent ancestor whose ledger role is not lead (no row counts as not
/// lead), or an own `--agent` / `JG_AGENT` that names a registered agent
/// that is not the lead. Allowed: the lead, and nobody (a human at a plain
/// terminal), and an own name that matches no agent (also a human: without
/// an agent ancestor the name proves nothing either way).
fn lead_refusal(caller: &Caller, role: Option<Role>) -> Option<String> {
    let agent = caller.agent.as_deref()?;
    match role {
        Some(Role::Lead) => None,
        Some(r) => Some(format!("{agent} is a {}", r.as_str())),
        None if caller.from_ancestor => Some(format!("{agent} is not a registered agent")),
        None => None,
    }
}

/// Refuse a lead-only CLI command (`what`, e.g. "task add") unless the
/// caller is the lead or a human. The caller is resolved like `jonggrang
/// mcp` does ([`resolve`]): an agent ancestor wins over `flag` and
/// `JG_AGENT`, so `--agent lead` does not make a worker the lead. Returns
/// who acts: the agent, or None for a human.
pub(crate) fn require_lead(
    p: &crate::project::Project,
    flag: Option<String>,
    what: &str,
) -> anyhow::Result<Option<String>> {
    let caller = resolve(&p.root, flag, false);
    caller.report_mismatch(&p.ledger, what);
    if let Some(why) = lead_refusal(&caller, caller.role(&p.ledger)) {
        let _ = p.ledger.emit(
            "identity.refused",
            None,
            caller.agent.as_deref(),
            serde_json::json!({ "command": what, "reason": why }),
        );
        anyhow::bail!(
            "{what} refused: only the lead may run it ({why}); link_send the lead to propose it"
        );
    }
    Ok(caller.agent)
}

/// The agent a CLI command acts for in project `root`: an agent ancestor
/// wins over `flag` (`--agent`) and `JG_AGENT`, with a warning when they
/// name someone else. None: nobody (a human).
pub(crate) fn acting_agent(p: &crate::project::Project, flag: Option<String>) -> Option<String> {
    let caller = resolve(&p.root, flag, false);
    caller.report_mismatch(&p.ledger, "cli");
    caller.agent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lead_only_commands_refuse_workers_and_allow_the_lead_and_humans() {
        let anc = |a: &str| caller_from(Some(a.into()), None, None, None, "/p".into());
        let own = |a: &str| caller_from(None, None, Some(a.into()), None, "/p".into());
        // A worker, whether named by its ancestor or by its own env.
        assert!(lead_refusal(&anc("w1"), Some(Role::Worker)).is_some());
        assert!(lead_refusal(&anc("r1"), Some(Role::Reviewer)).is_some());
        assert!(lead_refusal(&own("w1"), Some(Role::Worker)).is_some());
        // An ancestor with no ledger row is not trusted as the lead.
        assert!(lead_refusal(&anc("ghost"), None).is_some());
        // The lead.
        assert!(lead_refusal(&anc("lead"), Some(Role::Lead)).is_none());
        assert!(lead_refusal(&own("lead"), Some(Role::Lead)).is_none());
        // A human: nobody, or an own name that is no agent.
        let human = caller_from(None, None, None, None, "/p".into());
        assert!(lead_refusal(&human, None).is_none());
        assert!(lead_refusal(&own("me"), None).is_none());
        // `--agent lead` under a worker ancestor still acts as the worker.
        let w = caller_from(
            Some("w1".into()),
            None,
            Some("lead".into()),
            None,
            "/p".into(),
        );
        assert_eq!(w.agent.as_deref(), Some("w1"));
        assert!(lead_refusal(&w, Some(Role::Worker)).is_some());
    }

    fn c(anc: Option<&str>, own: Option<&str>) -> Caller {
        caller_from(
            anc.map(Into::into),
            None,
            own.map(Into::into),
            None,
            PathBuf::from("/p"),
        )
    }

    #[test]
    fn the_ancestor_wins_over_the_own_env() {
        let x = c(Some("worker-1"), Some("lead"));
        assert_eq!(x.agent.as_deref(), Some("worker-1"));
        assert!(x.from_ancestor);
        assert_eq!(x.env_agent.as_deref(), Some("lead"));
        let same = c(Some("worker-1"), Some("worker-1"));
        assert_eq!(same.env_agent, None);
    }

    #[test]
    fn without_an_ancestor_the_own_env_names_the_agent() {
        let x = c(None, Some("worker-2"));
        assert_eq!(x.agent.as_deref(), Some("worker-2"));
        assert!(!x.from_ancestor && x.env_agent.is_none());
        assert_eq!(c(None, None).agent, None);
    }

    #[test]
    fn the_ancestors_pane_wins() {
        let x = caller_from(
            None,
            Some("a:1".into()),
            None,
            Some("b:2".into()),
            "/p".into(),
        );
        assert_eq!(x.pane.as_deref(), Some("a:1"));
        let y = caller_from(None, None, None, Some("b:2".into()), "/p".into());
        assert_eq!(y.pane.as_deref(), Some("b:2"));
    }

    #[test]
    fn role_comes_from_the_ledger_and_mismatches_are_recorded() {
        let d = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(d.path()).unwrap();
        for (id, role) in [("w1", Role::Worker), ("lead", Role::Lead)] {
            p.ledger
                .register_agent(jg_proto::AgentInfo {
                    id: id.into(),
                    name: format!("{id}-name"),
                    aliases: vec![],
                    role,
                    kind: "claude".into(),
                    pane_id: None,
                    status: "idle".into(),
                    context_used: None,
                    last_seen: 0,
                })
                .unwrap();
        }
        // JG_ROLE plays no part: the row of w1 says worker.
        let x = c(Some("w1"), Some("lead"));
        assert_eq!(x.role(&p.ledger), Some(Role::Worker));
        assert!(x.report_mismatch(&p.ledger, "mcp"));
        let ev = p
            .ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .find(|e| e.kind == "identity.mismatch")
            .unwrap();
        assert_eq!(ev.data["env"], "lead");
        assert_eq!(ev.data["used"], "w1");
        // The same agent by name is no mismatch; an unknown agent has no role.
        assert!(!c(Some("w1"), Some("w1-name")).report_mismatch(&p.ledger, "mcp"));
        assert_eq!(c(None, Some("ghost")).role(&p.ledger), None);
        assert_eq!(c(None, Some("lead-name")).role(&p.ledger), Some(Role::Lead));
    }
}

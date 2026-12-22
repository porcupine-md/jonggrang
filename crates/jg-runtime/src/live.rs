//! Agent liveness: what candi says about each registered agent's pane. The
//! board, `watch`, `jonggrang link list` and the MCP `link_list` tool all use
//! [`live_view`], so they agree on who is gone.
use jg_proto::{AgentInfo, Result};
use std::collections::HashMap;

/// What candi says about an agent's pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneLive {
    /// `pane.get` answered.
    Alive,
    /// `pane.get` said `pane_not_found`.
    Gone,
    /// No pane recorded, or candi not reachable: cannot tell.
    Unknown,
}

/// The two questions [`live_view`] asks the runtime. [`crate::Candi`]
/// implements it; tests use a fake.
pub trait PaneProbe {
    /// `Ok(false)` only when the pane is known to be gone; transport errors
    /// stay errors (unknown, not gone).
    fn probe_pane(&self, pane_id: &str) -> Result<bool>;
    /// The agent's live status in that pane (idle, working, …).
    fn probe_status(&self, pane_id: &str) -> Result<String>;
}

impl PaneProbe for crate::Candi {
    fn probe_pane(&self, pane_id: &str) -> Result<bool> {
        crate::Candi::pane_exists(self, pane_id)
    }
    fn probe_status(&self, pane_id: &str) -> Result<String> {
        jg_proto::Runtime::agent_status(self, pane_id)
    }
}

/// candi's view of each agent: its live status (only agents candi can tell
/// about; `gone` when its pane is closed) and whether its pane exists.
/// `h` is `None` when candi is not reachable: everything is then unknown and
/// callers fall back to the ledger's last report.
pub fn live_view(
    h: Option<&dyn PaneProbe>,
    agents: &[AgentInfo],
) -> (HashMap<String, String>, HashMap<String, PaneLive>) {
    let mut live: HashMap<String, String> = HashMap::new();
    let mut panes: HashMap<String, PaneLive> = HashMap::new();
    for a in agents {
        let state = match (h, a.pane_id.as_deref().filter(|s| !s.is_empty())) {
            (Some(h), Some(pane)) => match h.probe_pane(pane) {
                Ok(true) => {
                    if let Ok(st) = h.probe_status(pane) {
                        live.insert(a.id.clone(), st);
                    }
                    PaneLive::Alive
                }
                Ok(false) => {
                    live.insert(a.id.clone(), "gone".into());
                    PaneLive::Gone
                }
                Err(_) => PaneLive::Unknown,
            },
            _ => PaneLive::Unknown,
        };
        panes.insert(a.id.clone(), state);
    }
    (live, panes)
}

/// An agent's status as everyone should show it: candi's live one when
/// known (`gone` for a closed pane), else the ledger's.
pub fn shown_status(a: &AgentInfo, live: &HashMap<String, String>) -> String {
    live.get(&a.id).cloned().unwrap_or_else(|| a.status.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jg_proto::{Error, Role};

    /// Panes `w:alive` (status "idle") and `w:err` (transport error) exist in
    /// this fake; every other pane is gone.
    struct Fake;
    impl PaneProbe for Fake {
        fn probe_pane(&self, pane_id: &str) -> Result<bool> {
            match pane_id {
                "w:alive" => Ok(true),
                "w:err" => Err(Error::Other("socket closed".into())),
                _ => Ok(false),
            }
        }
        fn probe_status(&self, _: &str) -> Result<String> {
            Ok("idle".into())
        }
    }

    fn agent(name: &str, pane: Option<&str>) -> AgentInfo {
        AgentInfo {
            id: name.into(),
            name: name.into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: pane.map(Into::into),
            status: "working".into(),
            context_used: None,
            last_seen: 0,
        }
    }

    #[test]
    fn gone_alive_unknown() {
        let agents = vec![
            agent("a", Some("w:alive")),
            agent("g", Some("w:dead")),
            agent("e", Some("w:err")),
            agent("n", None),
            agent("s", Some("")),
        ];
        let (live, panes) = live_view(Some(&Fake), &agents);
        assert_eq!(panes["a"], PaneLive::Alive);
        assert_eq!(panes["g"], PaneLive::Gone);
        assert_eq!(panes["e"], PaneLive::Unknown);
        assert_eq!(panes["n"], PaneLive::Unknown);
        assert_eq!(panes["s"], PaneLive::Unknown);
        let shown: Vec<String> = agents.iter().map(|a| shown_status(a, &live)).collect();
        assert_eq!(shown, ["idle", "gone", "working", "working", "working"]);
    }

    #[test]
    fn no_runtime_keeps_ledger_status() {
        let agents = vec![agent("g", Some("w:dead"))];
        let (live, panes) = live_view(None, &agents);
        assert!(live.is_empty());
        assert_eq!(panes["g"], PaneLive::Unknown);
        assert_eq!(shown_status(&agents[0], &live), "working");
    }
}

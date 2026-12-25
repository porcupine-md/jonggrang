use serde::{Deserialize, Serialize};

use super::agents::AgentInfo;
use super::panes::{PaneInfo, PaneLayoutSnapshot};
use super::tabs::TabInfo;
use super::workspaces::WorkspaceInfo;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionSnapshot {
    pub version: String,
    pub protocol: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused_workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused_tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused_pane_id: Option<String>,
    pub workspaces: Vec<WorkspaceInfo>,
    pub tabs: Vec<TabInfo>,
    pub panes: Vec<PaneInfo>,
    pub layouts: Vec<PaneLayoutSnapshot>,
    pub agents: Vec<AgentInfo>,
}

/// `session.stop` / `session.delete`: a candi session on the server's machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionNameParams {
    /// Session name as `session.list` reports it (`default` for the default session).
    pub name: String,
}

/// Poll a job started by `session.list`, `session.stop` or `session.delete`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionJobParams {
    pub job: String,
}

/// A jonggrang project whose `.jonggrang/runtime.json` names a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionProjectInfo {
    /// Project root on the server's machine.
    pub root: String,
    /// Agents of the team that are not gone (`jonggrang status`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents_live: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tasks_done: Option<u32>,
    /// Tasks on the board, cancelled ones left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tasks_total: Option<u32>,
}

/// One candi session on the server's machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionEntryInfo {
    pub name: String,
    pub default: bool,
    pub running: bool,
    /// The session of the server that answered.
    #[serde(default)]
    pub current: bool,
    /// Counts of a running session; absent when it did not answer in time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspaces: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panes: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<SessionProjectInfo>,
    /// Names of the jonggrang teams in a running session: its workspaces
    /// labelled `jonggrang:<name>`, in workspace order. The same rule as
    /// `jonggrang attach`'s session picker.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<String>,
}

/// Outcome of a session job: the session list after the action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionJobOutcome {
    pub success: bool,
    /// Why the action failed (the list is still the current one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub sessions: Vec<SessionEntryInfo>,
    /// `session.stop` named the answering server's own session: it stops
    /// shortly after this outcome is handed out, and clients should detach.
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub stopping_current: bool,
}

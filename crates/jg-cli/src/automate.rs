//! Automations: the optional `automations:` block of jonggrang.yaml and the
//! board round that acts on it. Scaffold only: task `automations` fills in
//! [`Config`], [`validate`], [`State`] and [`tick`]. team.rs parses the
//! block into `Team::automations` and calls [`validate`]; engine.rs keeps
//! [`State`] in `Engine::automate` and calls [`tick`] each round, so the
//! filling task edits this file only.
use crate::engine::Engine;
use crate::project::Project;
use jg_proto::AgentInfo;
use jg_runtime::Candi;
use serde::{Deserialize, Serialize};

/// The `automations:` block. Empty for now; left out of the file (and of
/// `up --json`) while it equals the default.
#[derive(Default, Deserialize, Serialize, PartialEq, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Config {}

impl Config {
    /// True when the block says nothing (then it is not written).
    pub fn is_default(&self) -> bool {
        *self == Config::default()
    }
}

/// Check the block; `src` is the team file's text, for line numbers in
/// errors (see `team::key_line`).
pub fn validate(_cfg: &Config, _src: &str) -> anyhow::Result<()> {
    Ok(())
}

/// Automation state kept across board rounds.
#[derive(Debug, Default)]
pub struct State {}

/// One automations round. `agents` is every registered agent; the team file
/// is `crate::team::Team::load_or_default(&p.root)`, the ledger `p.ledger`,
/// this module's state `eng.automate`. No-op for now.
pub fn tick(_p: &Project, _h: &Candi, _agents: &[AgentInfo], _eng: &mut Engine) -> anyhow::Result<()> {
    Ok(())
}

//! Review flow in the orchestrator: route tasks in `review` to a reviewer
//! and act on verdicts, once per round.
//!
//! Scaffold: filled in by the `review-flow` task. [`tick`] runs from
//! `Engine::tick` after the round's deliveries and nudges (only when candi
//! is reachable), before `autoscale::tick`. Keep state across rounds in
//! [`State`] (held by the engine as `eng.reviewflow`) and log actions with
//! `eng.note(..)`.
use crate::engine::Engine;
use crate::project::Project;
use jg_proto::AgentInfo;
use jg_runtime::Candi;

/// Review-flow state kept across rounds.
#[derive(Debug, Default)]
pub struct State {}

/// One review-flow round. `agents` is every registered agent. No-op for now.
pub fn tick(
    _p: &Project,
    _h: &Candi,
    _agents: &[AgentInfo],
    _eng: &mut Engine,
) -> anyhow::Result<()> {
    Ok(())
}

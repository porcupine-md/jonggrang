//! Autoscale: add or stop workers to match the ready queue, once per
//! orchestrator round.
//!
//! Scaffold: filled in by the `autoscale` task. [`tick`] runs from
//! `Engine::tick` after the round's deliveries and nudges (only when candi
//! is reachable). Keep state across rounds in [`State`] (held by the engine
//! as `eng.autoscale`) and log actions with `eng.note(..)`.
use crate::engine::Engine;
use crate::project::Project;
use jg_proto::AgentInfo;
use jg_runtime::Candi;

/// Autoscale state kept across rounds.
#[derive(Debug, Default)]
pub struct State {}

/// One autoscale round. `agents` is every registered agent. No-op for now.
pub fn tick(
    _p: &Project,
    _h: &Candi,
    _agents: &[AgentInfo],
    _eng: &mut Engine,
) -> anyhow::Result<()> {
    Ok(())
}

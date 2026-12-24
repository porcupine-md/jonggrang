//! `HookDecision` -> the agent's native hook output. Dispatches to the registry.
use crate::harness;
use crate::HookOutput;
use jg_proto::{HookDecision, HookEvent};

/// Render for `kind`. Always exit 0: Claude reads the JSON decision on stdout;
/// Pi's extension parses the serialized `HookDecision`. An unknown kind uses
/// the non-Claude serialization (fail-open path in [`crate::run`]).
pub fn render(kind: &str, event: HookEvent, d: &HookDecision) -> HookOutput {
    harness::render(kind, event, d)
}

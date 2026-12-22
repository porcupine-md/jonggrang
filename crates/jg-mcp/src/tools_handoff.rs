//! Task handoff tools (pass a claimed task and its leases to another agent).
//!
//! Scaffold: filled in by the `task-handoff` task. Add tool schemas to
//! [`defs`] (appended to `tool_defs()` after the core tools) and dispatch
//! them in [`call`] (tried after the core tools; return `None` for names
//! this module does not own). Tests go in `tests_handoff.rs`.
use crate::{Server, ToolOut};
use serde_json::{Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    Vec::new()
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(_srv: &Server, _name: &str, _args: &Map<String, Value>) -> Option<ToolOut> {
    None
}

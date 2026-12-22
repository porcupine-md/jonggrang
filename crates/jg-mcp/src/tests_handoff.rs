//! Tests for `tools_handoff.rs`. Scaffold: filled in by the `task-handoff` task.
//! Fixtures (`FakeLedger`, `FakeInbox`, `call`, `worker`, `ident`, …)
//! come from `tests.rs`.
#![allow(unused_imports)]
use crate::tests::*;
use serde_json::json;

/// Tool names `tools_handoff::defs()` lists, in order. `tests.rs` checks the full
/// `tools/list` against core tools followed by each module's `TOOLS`.
pub(crate) const TOOLS: &[&str] = &[];

#[test]
fn defs_match_tools() {
    let names: Vec<String> = crate::tools_handoff::defs()
        .iter()
        .map(|d| d["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(names, TOOLS);
}

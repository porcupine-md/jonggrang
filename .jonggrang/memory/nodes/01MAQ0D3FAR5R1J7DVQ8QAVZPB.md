---
id: 01MAQ0D3FAR5R1J7DVQ8QAVZPB
kind: decision
title: A failed gate re-runs in a git worktree under .git/jg-gate/ with only the task's files; its result decides
about:
- crates/jg-core/src/gate.rs
- crates/jg-core/src/gate/**
- crates/jg-core/src/lib.rs
links: []
supersedes: []
by:
  agent: a7
  task: gate-isolate
  branch: master
created: 2026-12-25T16:26:34Z
---

jg-core gate/rerun.rs (SqliteLedger::gate_rerun_isolated) runs from finish_with after a shared failure. Own files = touched + changed under own lease globs, minus paths another task leases now, plus the Cargo.lock of a changed Cargo.toml. IsolatedTree's Drop removes the worktree (also on timeout or panic) and never runs `git worktree prune`. The result is in GateResult.isolated and a task.gate_isolated event (SqliteLedger::last_gate_rerun reads it back).

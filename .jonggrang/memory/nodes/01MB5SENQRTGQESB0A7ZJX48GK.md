---
id: 01MB5SENQRTGQESB0A7ZJX48GK
kind: decision
title: After task_handoff, or at the context_handoff limit, next_task refuses until a fresh launch
about:
- crates/jg-core/src/fresh.rs
- crates/jg-core/src/lib.rs
- crates/jg-core/src/handoff.rs
- crates/jg-cli/src/watchdog.rs
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a87
  task: handoff-reclaim-guard
  branch: master
created: 2026-12-31T10:13:42Z
---

jg_core::fresh: meta agent.needs_fresh.<id> is set by tx_handoff and cleared only by register_agent with status "starting" (every agent launch/restart). Workers at context >= meta watchdog.context_handoff (default 90) are refused too. The watchdog writes that meta each round, and 0 when disabled turns the whole guard off. A new launch path must register with status starting and context None, or the agent stays refused.

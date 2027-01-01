---
id: 01MB7WX8TH0VDFDRFTHHW8VSQ7
kind: module
title: 'Agent state: jg_core::agentstate + jg_hook::harness::state; recorded in jg-cli hook.rs after each managed hook'
about:
- crates/jg-core/src/agentstate.rs
- crates/jg-hook/src/harness/state.rs
- crates/jg-cli/src/hook.rs
- crates/jg-mcp/src/**
links: []
supersedes: []
by:
  agent: a101
  task: agent-state-core
  branch: master
created: 2027-01-01T05:52:35Z
---

Signals (Working/Stopped/Started/Prompt) come from harness::state::{from_event,from_notification}; SqliteLedger::record_agent_signal folds them (read-only when unchanged), emits agent.state {state,from,since,detail}. agent_state()/agent_states() derive failed for gone agents still holding a task. set_agent_state/mark_agent_failed for callers (watchdog, API).

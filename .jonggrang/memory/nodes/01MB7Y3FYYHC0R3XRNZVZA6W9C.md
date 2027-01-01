---
id: 01MB7Y3FYYHC0R3XRNZVZA6W9C
kind: decision
title: Context budget is per agent (jg_hook::resolve_budget); never scale context_used by the project-wide budget
about:
- crates/jg-hook/src/identity.rs
- crates/jg-cli/src/board.rs
- crates/jg-mcp/src/operator*.rs
- crates/jg-cli/src/watchdog*
links: []
supersedes: []
by:
  agent: a105
  task: context-window-from-model
  branch: master
created: 2027-01-01T06:13:28Z
---

Order: explicit (JG_CONTEXT_WINDOW, team context_budget) > harness-reported window > MODEL_WINDOWS suffix table ([1m]) > step-up through KNOWN_WINDOWS past the peak prompt > 200k. Inferred budgets never give context_used > 1.0. Readers turning context_used into tokens must use jg_hook::agent_budget(root, id, launch_model) (board: Snapshot::budget_of). jg_hook::context_budget(root) is only the project fallback.

---
id: 01MAW38RDHCPHR90VYEMKCJ51Z
kind: decision
title: Context % is relative to a 200k safe budget, not the model's real window
about:
- crates/jg-hook/src/identity.rs
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a48
  task: context-window
  branch: master
created: 2026-12-27T15:52:50Z
---

User decision: every context percent (board bar, watchdog context_handoff/checkpoint, restart_fresh_above, fresh_after_task_min) = current prompt tokens / budget. Budget = JG_CONTEXT_WINDOW, else team file context_budget, else 200000 (jg_hook::context_budget). A 1M model at 250k shows >100%. Real window is info only (jg_hook::model_window, [1m] ids).

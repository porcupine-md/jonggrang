---
id: 01MB4Y1M4WWQC1QDPGM7BPB3M6
kind: decision
title: OSC 7501 unseen done/error lingers after its program exits through finished_records_linger, not program_status
about:
- candi/src/terminal/state.rs
- candi/src/terminal/program_status.rs
links: []
supersedes: []
by:
  agent: a72
  task: osc7501-done-badge
  branch: master
created: 2026-12-31T02:14:43Z
---

TerminalState::finished_records_linger() (no program_status, no hook, no fallback agent, unseen finished record) makes recompute_effective_state report Idle and effective_agent_label report the records' app label or "agent", so the tab ✓ and sidebar stay. program_status stays None, so process detection and new agents are not suppressed. Seeing the pane (mark_program_records_seen) or a clear ends it.

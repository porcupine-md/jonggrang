---
id: 01MB8T93PHPYX0R18MQ5R7G2MQ
kind: fact
title: 'pane.process has no exit_code: candi never sees a foreground job''s exit status'
about:
- crates/jg-mcp/src/operator_events.rs
- crates/jg-mcp/src/operator_spec.rs
links: []
supersedes: []
by:
  agent: a115
  task: events-gaps
  branch: master
created: 2027-01-01T14:25:52Z
---

The foreground program is the shell's child and the shell reaps it. candi knows only its own pane child's wait status (PaneDied/ChildExitReason), which maps to a pane closing, not to pane.process. Don't re-add a null exit_code.

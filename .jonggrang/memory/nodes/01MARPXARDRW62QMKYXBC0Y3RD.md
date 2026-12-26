---
id: 01MARPXARDRW62QMKYXBC0Y3RD
kind: fact
title: jonggrang agent restart already starts a new harness session (no --resume)
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a34
  task: fresh-reuses-slot
  branch: master
created: 2026-12-26T08:19:09Z
---

relaunch/launch run the harness with no --resume/--continue, so every jonggrang restart is a fresh context. candi's agent_resume only covers candi's own session restore. A 'fresh restart' only adds signalling: a task note, a message to the lead, an event (agentcmd::restart_fresh_if_full).

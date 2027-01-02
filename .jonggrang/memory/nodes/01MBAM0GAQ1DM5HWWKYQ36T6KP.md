---
id: 01MBAM0GAQ1DM5HWWKYQ36T6KP
kind: fact
title: '`jonggrang task handoff` is the CLI twin of task_handoff; e2e drives idle fakes with it'
about:
- e2e/**
- crates/jg-cli/src/task.rs
links: []
supersedes: []
by:
  agent: a121
  task: handoff-releases-leases
  branch: master
created: 2027-01-02T07:14:47Z
---

With E2E_FAKE_IDLE=1 a scenario can act as an agent (`as: worker-1`) through the CLI: task next, then task handoff. e2e/53-handoff-fresh-restart.yaml uses it; the watchdog restarts the agent within about a second.

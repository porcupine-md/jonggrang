---
id: 01MB4YCAX8C632RHREZM1VTHY3
kind: gotcha
title: 'Client shell tests: snapshot changes need a bumped revision; Done is projected only after seeing Working'
about:
- candi/src/client/shell/tests/**
- candi/src/client/shell/endpoint_agent_state.rs
links: []
supersedes: []
by:
  agent: a71
  task: osc7501-toasts
  branch: master
created: 2026-12-31T02:20:34Z
---

set_snapshot ignores a snapshot with an unchanged revision, and endpoint_agent_state projects Idle/Done as Done only if it observed Working (or server completions). Unit tests must go Working -> ... -> Done with increasing revision and state_change_seq.

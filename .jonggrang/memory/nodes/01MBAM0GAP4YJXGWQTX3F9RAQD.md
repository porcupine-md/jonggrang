---
id: 01MBAM0GAP4YJXGWQTX3F9RAQD
kind: gotcha
title: A relaunch must register with context_used None unless it resumes the session
about:
- crates/jg-cli/src/agentcmd/**
links: []
supersedes: []
by:
  agent: a121
  task: handoff-releases-leases
  branch: master
created: 2027-01-02T07:14:47Z
---

revive.rs used ..info.clone(), which kept the old session's context_used. fresh::tx_refusal then refused the fresh session ('context at the limit') until its first heartbeat.

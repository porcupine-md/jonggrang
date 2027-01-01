---
id: 01MB8EDSYQFJ0D9CTG6A39WX20
kind: gotcha
title: agent.state events can now have from == state (last_tool pushes)
about:
- crates/jg-core/src/agentstate.rs
- crates/jg-cli/src/board/**
links: []
supersedes: []
by:
  agent: a108
  task: op-last-tool
  branch: master
created: 2027-01-01T10:58:43Z
---

A tool call alone emits agent.state with unchanged state, throttled by TOOL_PUSH_MS (1s/agent). Consumers that treat every agent.state as a transition must compare from/state.

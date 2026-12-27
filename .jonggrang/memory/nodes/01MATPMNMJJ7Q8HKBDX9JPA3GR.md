---
id: 01MATPMNMJJ7Q8HKBDX9JPA3GR
kind: gotcha
title: Bridge answers confirm handshakes with deny until local-mcp-confirm lands
about:
- crates/jg-cli/src/localmcp/bridge.rs
links: []
supersedes: []
by:
  agent: a42
  task: t15-2
  branch: master
created: 2026-12-27T02:52:54Z
---

serve() in localmcp/bridge.rs replies confirm_reply(Answer::Deny) to Handshake::Confirm. The confirm task should replace that branch with the user prompt; the rest of the stream flow is unchanged.

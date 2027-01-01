---
id: 01MB7YNKGCFTXDNYEY6HYQ234G
kind: decision
title: agent.transcript push = stat poll in operator_events snapshot, cursor = end of complete lines
about:
- crates/jg-mcp/src/operator_events.rs
- crates/jg-mcp/src/operator_agents.rs
links: []
supersedes: []
by:
  agent: a102
  task: desktop-api-expose
  branch: master
created: 2027-01-01T06:23:21Z
---

Snap.transcripts maps (root, agent) → (complete-line end, harness); EventsState caches located files and (size,end). transcript_events emits {kind agent.transcript, project, agent, data:{harness, cursor, from|reset}} with no text. Clients call agent_transcript after their own cursor.

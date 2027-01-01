---
id: 01MB8CJYCWP5XZH2GKKYJY1RQM
kind: convention
title: 'Harness transcript support is decided in one place: jg_hook::transcript::supported'
about:
- crates/jg-hook/src/transcript.rs
- crates/jg-mcp/src/operator_agents.rs
links: []
supersedes: []
by:
  agent: a102
  task: transcript-pi-opencode
  branch: master
created: 2027-01-01T10:26:34Z
---

jg-mcp's operator_agents::transcript_supported (agent_transcript, harness_status.transcript, the operator_events watcher) delegates to transcript::supported. Adding a harness reader means extending format_of in transcript.rs, then updating the '(opencode, …)' wording in the operator_agents/operator_spec descriptions and regenerating the spec and SDKs.

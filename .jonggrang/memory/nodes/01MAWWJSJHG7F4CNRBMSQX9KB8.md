---
id: 01MAWWJSJHG7F4CNRBMSQX9KB8
kind: decision
title: Resume = claude --resume <newest usage_cursors transcript stem>, never --continue
about:
- crates/jg-core/src/usage.rs
- crates/jg-cli/src/agentcmd/revive.rs
- crates/jg-hook/src/identity.rs
links: []
supersedes: []
by:
  agent: a50
  task: agent-revive
  branch: master
created: 2026-12-27T23:15:13Z
---

SqliteLedger::latest_session_source(agent) returns the transcript path the hook read last for that agent (usage_cursors.updated, ns). jg_hook::claude_session_id turns it into the id. --continue is unsafe: agents share one folder.

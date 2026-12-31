---
id: 01MB4Q6FSY9D7RP2W40E9ZZCVP
kind: decision
title: Agent harness sessions live in agent_sessions (jg-core sessions.rs); a NULL value means forgotten
about:
- crates/jg-core/src/sessions.rs
- crates/jg-hook/src/resume.rs
- crates/jg-cli/src/agentcmd/**
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a73
  task: agent-auto-resume
  branch: master
created: 2026-12-31T00:15:02Z
---

Hooks call Ledger::record_agent_session on every heartbeat and session_start (jg-hook resume.rs session_ref). Every fresh start (up, relaunch, relaunch_here without resume) calls forget_agent_session so an old conversation never comes back. With no row at all, agent_session falls back to the newest claude transcript in usage_cursors (older ledgers).

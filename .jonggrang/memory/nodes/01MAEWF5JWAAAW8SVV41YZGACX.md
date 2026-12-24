---
id: 01MAEWF5JWAAAW8SVV41YZGACX
kind: convention
title: Compare agents by id (canon_agent); show them with AgentNames
about:
- crates/jg-cli/src/**
- crates/jg-mcp/**
- crates/jg-hook/src/decide.rs
- crates/jg-runtime/src/live.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: agent-identity
  branch: master
created: 2026-12-22T12:43:52Z
---

SqliteLedger and SqliteInbox resolve id/name/alias internally, but any code comparing an agent string itself (t.assignee == me, lease holder == me, a.id == from) must first canon_agent(ledger, who). For output use AgentNames::of(ledger).name(id). board::snapshot already rewrites assignee/holder/event agent/wait agent to names, so board/tui code works on names; jg_runtime::live_view maps and engine meta keys (kickoff:, wake:, nudge:) are keyed by id. Inbox reads return names in from/to.

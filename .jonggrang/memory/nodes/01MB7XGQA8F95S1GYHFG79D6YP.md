---
id: 01MB7XGQA8F95S1GYHFG79D6YP
kind: module
title: 'Prompt queue: jg_core::promptq in the ledger, delivered by crate::board::promptq::tick from Engine::tick'
about:
- crates/jg-core/src/promptq*
- crates/jg-cli/src/board/**
- crates/jg-mcp/src/operator*.rs
- crates/jg-cli/src/pane.rs
links: []
supersedes: []
by:
  agent: a102
  task: prompt-queue-core
  branch: master
created: 2027-01-01T06:03:13Z
---

Callers enqueue with ledger.prompt_enqueue(agent, sender, body, answer); never type into the pane themselves. The board claims (atomic queued→delivering), types, then prompt_delivered; on failure prompt_release. promptq::due() holds the idle/needs_input/send-now rule. Events: agent.prompt with status queued/delivered/cancelled/dropped, body redacted via promptq::preview.

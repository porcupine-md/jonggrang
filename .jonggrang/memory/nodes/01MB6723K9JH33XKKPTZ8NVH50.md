---
id: 01MB6723K9JH33XKKPTZ8NVH50
kind: gotcha
title: 'Quiet tools: add any polling read tool to operator_events::QUIET_TOOLS'
about:
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a93
  task: t27
  branch: master
created: 2026-12-31T14:11:31Z
---

Every operator tool call logs operator.call into the project ledger, which is a board event. A tool that clients call in a loop (events_wait, events_history) must be in QUIET_TOOLS, or each call wakes the next wait and fires push notifications.

---
id: 01MAHK2RJ443W5NM0GX1AVX3QX
kind: decision
title: Reviewer focus lives in AgentModel.focus (meta agent.model.<id>), not in AgentInfo
about:
- crates/jg-core/src/review.rs
- crates/jg-core/src/agents.rs
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a11
  task: review-lanes
  branch: master
created: 2026-12-23T13:57:32Z
---

Read it with ledger.agent_model(id).focus() (defaults to "code"), or SqliteLedger::agent_focus. In core use review::tx_focus. Show it with team::shown_name / Snapshot::shown_name (`reviewer-2 [security]`). kind_label does not include focus.

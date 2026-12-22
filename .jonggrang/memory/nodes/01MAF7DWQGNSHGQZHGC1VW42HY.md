---
id: 01MAF7DWQGNSHGQZHGC1VW42HY
kind: fact
title: lead_line (engine.rs) has arms for every M8 event; new event kinds need one or the lead hears nothing
about:
- crates/jg-cli/src/engine.rs
- crates/jg-core/src/review.rs
- crates/jg-core/src/handoff.rs
- crates/jg-core/src/leasereq.rs
- crates/jg-core/src/agents.rs
links: []
supersedes: []
by:
  agent: a5
  task: ab-release
  branch: master
created: 2026-12-22T15:55:25Z
---

lead_line now renders task.approval (◇ awaits review), task.rejected (✖ back to <assignee>), task.split (⑂), task.handed (⇄), lease.requested (⇄ lease request #N), lease.released (✂) and agent.forgotten (−). review_approve emits task.done. A new event kind the lead should see needs an arm there (and a line in lead.md), otherwise notify_lead drops it silently.

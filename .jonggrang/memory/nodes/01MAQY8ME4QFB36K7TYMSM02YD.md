---
id: 01MAQY8ME4QFB36K7TYMSM02YD
kind: gotcha
title: Bot relay posts only the lead's link messages to `bot`; never trust the sender of a message bound for a public comment
about:
- crates/jg-cli/src/bot/relay.rs
- crates/jg-cli/src/bot/**
links: []
supersedes: []
by:
  agent: a17
  task: bot-relay
  branch: master
created: 2026-12-26T01:08:25Z
---

relay tick checks Reply.from against link::lead_name(root) at tick time (fallback: Pending.lead). Messages to `bot` from workers/reviewers are acked and logged, never posted: workers read forge text, so any-sender would be a prompt-injection path to a public comment.

---
id: 01MAQXTVG477ANPPCHN3514JDK
kind: decision
title: 'Bot relay: leads answer forge questions with link_send to `bot`, tagged [relay rN]'
about:
- crates/jg-cli/src/bot/**
- docs/bot.md
links: []
supersedes: []
by:
  agent: a17
  task: bot-relay
  branch: master
created: 2026-12-26T01:00:54Z
---

Relay sends from link identity `bot` (relay::SENDER) and reads unread messages to `bot` in each team root that has an open question (state.work[relay].pending). Untagged replies go to the oldest open question for that lead. Answers are run through crate::ci::redact (jg_hook redact alone misses ghp_/sk- tokens).

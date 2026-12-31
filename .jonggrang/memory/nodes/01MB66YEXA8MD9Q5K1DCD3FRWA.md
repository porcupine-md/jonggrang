---
id: 01MB66YEXA8MD9Q5K1DCD3FRWA
kind: fact
title: Fake operator (tests/common) scripts events by cursor and offers push via spec_host_with(lite, push)
about:
- crates/jonggrang-sdk/tests/**
links: []
supersedes: []
by:
  agent: a94
  task: t28
  branch: master
created: 2026-12-31T14:09:31Z
---

Cursor none -> spec example (c2); c2 -> reset (c3); c3 -> task.claimed t9 (c4); later -> 50 ms empty page. With push on and the client's opt-in, events/subscribe replays the same script as notifications; an unknown cursor answers reset. events/subscribe and events/unsubscribe calls are logged like tools in calls.jsonl.

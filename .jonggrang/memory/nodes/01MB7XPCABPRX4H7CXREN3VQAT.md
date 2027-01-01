---
id: 01MB7XPCABPRX4H7CXREN3VQAT
kind: decision
title: Prompt queue delivers to `idle` and `blocked` agents alike; `needs_input` only for answers, never `working`/`failed`
about:
- crates/jg-core/src/promptq.rs
- crates/jg-cli/src/board/promptq.rs
links: []
supersedes: []
by:
  agent: a102
  task: prompt-queue-core
  branch: master
created: 2027-01-01T06:06:18Z
---

A blocked agent's turn has ended and it waits at its prompt, typically for the very info being queued (reviewer rejection of prompt-queue-core). The `fresh` check (state newer than last delivery, or SETTLE_SECS passed) applies to both.

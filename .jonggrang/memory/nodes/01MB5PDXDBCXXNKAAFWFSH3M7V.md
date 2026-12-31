---
id: 01MB5PDXDBCXXNKAAFWFSH3M7V
kind: gotcha
title: 'Closing an iroh conn right after a write drops the unsent data: finish the stream and wait for the other side first'
about:
- crates/jg-tunnel/src/daemon/peers.rs
links: []
supersedes: []
by:
  agent: a84
  task: peer-review-fixes
  branch: master
created: 2026-12-31T09:20:52Z
---

pair_iroh lost B's decline because conn.close ran right after write_json, so A saw EOF and reported "no answer". It now calls send.finish() and then read_to_end on recv (the host finishes its side when done), capped by PAIR_LINGER, before closing.

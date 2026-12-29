---
id: 01MAZK3A6NJQ5YWW5VWH9J9D4R
kind: gotcha
title: 'iroh: keep the Connection alive until the peer read the reply'
about:
- crates/jg-tunnel/**
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-daemon
  branch: master
created: 2026-12-29T00:27:12Z
---

Dropping the last Connection handle right after SendStream::finish can lose the data. The daemon waits (5 s timeout) on conn.closed() after a pair reply, and the client closes after reading.

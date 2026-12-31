---
id: 01MB4RNXCRFA0YSC301RDFC2R5
kind: gotcha
title: 'portfwd::run: the -R end channel closes at once when there are no -R specs'
about:
- crates/jg-tunnel/src/portfwd.rs
links: []
supersedes: []
by:
  agent: a75
  task: tunnel-forward-cp-2
  branch: master
created: 2026-12-31T00:40:56Z
---

connect_once's mpsc sender is dropped when no -R exists, so `ended.recv()` returns None immediately; the select must match `Some(w)` only, or a -L-only forward reconnects in a loop.

---
id: 01MAT9FDBTH5ER336B1AW2DTHE
kind: decision
title: 'projects discovery: initialised .jonggrang/ only, 0.8 s parallel deadline, forgotten list in projects.json'
about:
- crates/jg-cli/src/projects.rs
- crates/jg-cli/src/projects/**
links: []
supersedes: []
by:
  agent: a40
  task: projects-backfill
  branch: master
created: 2026-12-26T23:02:51Z
---

projects/discover.rs finds projects via candi sessions (live pane.list cwds + saved session.json identity_cwd/pane cwds), <repo>.clones/*, and the cwd; a root counts only with .jonggrang/state.db. Live probes and the per-project `live()` check in report() run in threads with discover::PROBE_TIMEOUT so a hung server never stalls the picker. projects.json has an optional `forgotten` array: forget adds to it, record_in (up / projects add) removes from it, merge_in skips it.

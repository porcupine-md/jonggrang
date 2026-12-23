---
id: 01MAGM9SPKKSWNRJ4MXC8E30MR
kind: module
title: 'candi auto compact: client/shell/auto_compact.rs, ticked by the client timer loop'
about:
- candi/src/client/shell/**
- candi/src/client/mod.rs
links: []
supersedes: []
by:
  agent: a11
  task: auto-compact
  branch: master
created: 2026-12-23T04:59:37Z
---

AutoCompact (state.auto_compact) holds active, the debounce pending state, collapsed_sidebar and the (endpoint, root) pairs `compact on` was sent for. tick_auto_compact runs from client/mod.rs beside tick_jonggrang and reads last_composed_size. Tests drive it by setting last_composed_size and passing explicit Instants. Exec goes through start_jonggrang with JonggrangPurpose::Quiet (only failures surface).

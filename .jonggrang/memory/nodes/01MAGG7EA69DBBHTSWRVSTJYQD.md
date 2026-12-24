---
id: 01MAGG7EA69DBBHTSWRVSTJYQD
kind: decision
title: Client jonggrang commands run on the server via jonggrang.exec + jonggrang.exec.result polling
about:
- candi/src/client/shell/**
- candi/src/api/schema/jonggrang.rs
- candi/src/app/api/jonggrang.rs
links: []
supersedes: []
by:
  agent: a6
  task: shell-jonggrang-on-server
  branch: master
created: 2026-12-23T03:48:25Z
---

The client must never spawn jonggrang itself (remote attach runs it on the wrong machine). Use ClientShellState::start_jonggrang / run_jonggrang / run_jonggrang_job: they send jonggrang.exec {root,args without --root}; the server prepends --root and runs it in root. tick_jonggrang polls. To allow a new subcommand, extend jonggrang_exec_allowed in api/schema/jonggrang.rs (and its tests), or the server rejects it with invalid_request.

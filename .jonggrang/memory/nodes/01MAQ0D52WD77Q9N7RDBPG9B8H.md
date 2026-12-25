---
id: 01MAQ0D52WD77Q9N7RDBPG9B8H
kind: decision
title: Imported GitHub issue URL is stored in ledger meta, not on Task
about:
- crates/jg-cli/src/github.rs
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a13
  task: github-issue-import
  branch: master
created: 2026-12-25T16:26:36Z
---

`github.issue.<task>` = URL, kept for good, so re-import skips by URL. `github.open.<task>` = URL until the task is reported. crate::github::sync takes it with take_meta when the task is done or cancelled, so exactly one process comments. sync runs in Engine::tick (outside the candi block) and after CLI `task done` / `task cancel`.

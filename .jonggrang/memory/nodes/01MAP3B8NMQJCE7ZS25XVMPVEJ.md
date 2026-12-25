---
id: 01MAP3B8NMQJCE7ZS25XVMPVEJ
kind: convention
title: 'Board and status order: status group rank, newest first inside each group; task list stays insertion order'
about:
- crates/jg-cli/src/board.rs
links: []
supersedes: []
by:
  agent: a12
  task: board-newest-scroll
  branch: master
created: 2026-12-25T07:58:45Z
---

board::sort_newest_first needs list_tasks order (created_at, rowid) as input and reverses the index within rank(). Do not re-sort by created_at alone: tasks added in one second would tie.

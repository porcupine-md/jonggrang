---
id: 01MAHECRQ19M7TSE1G1CCDQH4W
kind: gotcha
title: Migration must prune only containers its own removal emptied; never prune a whole user JSON
about:
- crates/jg-hook/src/install.rs
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a11
  task: harness-files-global
  branch: master
created: 2026-12-23T12:35:37Z
---

Use install::remove_items / in_object / strip_hook_commands: each returns whether it removed something and drops a key only when that removal emptied it. A blanket prune of empty {}/[] deleted user settings like env:{} and permissions.deny:[] (reviewer catch). rewrite_or_remove leaves the file untouched when the doc equals the original.

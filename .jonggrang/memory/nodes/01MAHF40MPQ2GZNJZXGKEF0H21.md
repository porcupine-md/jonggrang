---
id: 01MAHF40MPQ2GZNJZXGKEF0H21
kind: gotcha
title: Bash heredocs mentioning the word `set` (e.g. `team set`) are denied by the env-dump guard
about:
- crates/jg-cli/**
links: []
supersedes: []
by:
  agent: a7
  task: team-wizard
  branch: master
created: 2026-12-23T12:48:19Z
---

A python/cat heredoc whose text contains a bare `set` token triggers the env-dump hook. Write such code with the Edit/Write tools instead.

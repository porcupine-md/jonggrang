---
id: 01MARJNRPP6KP0PKN70GHBZPD7
kind: gotcha
title: A cancelled task's assignee gets an unread link message, so its `task done` is refused in tests
about:
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: a28
  task: cancel-keeps-memory
  branch: master
created: 2026-12-26T07:05:07Z
---

Integration tests that cancel w1's task and then finish another task should use a second worker (w2) or read w1's inbox first; otherwise task done is refused for unread messages.

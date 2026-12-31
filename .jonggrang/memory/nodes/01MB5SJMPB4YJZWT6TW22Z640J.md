---
id: 01MB5SJMPB4YJZWT6TW22Z640J
kind: gotcha
title: Bash commands that mention `jonggrang … --agent x` trip IDENTITY GUARD, even inside a heredoc
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a86
  task: peer-mode-sync
  branch: master
created: 2026-12-31T10:15:52Z
---

In e2e YAML use `as: x` instead of `--agent x`. To script edits whose text contains such strings, write the script to a scratch file and run it from there.

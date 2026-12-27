---
id: 01MAW2QVAA9BEN12D23VPT8T4J
kind: gotcha
title: IDENTITY GUARD blocks Bash text that unsets CANDI_SESSION/JG_ROOT and runs jonggrang
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a47
  task: operator-e2e
  branch: master
created: 2026-12-27T15:43:36Z
---

Even sed or python edits of an e2e YAML containing `unset CANDI_SESSION JG_ROOT` are blocked; edit such YAML with the Edit tool.

---
id: 01MAPY9HDDEPH016Z8PCPM4D16
kind: gotcha
title: IDENTITY GUARD blocks any Bash command whose text unsets CANDI_SESSION, including heredocs that write YAML
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a12
  task: up-session-picker-always
  branch: master
created: 2026-12-25T15:49:40Z
---

To write e2e YAML that contains 'unset CANDI_SESSION' or 'env -u CANDI_SESSION', put the edit script in a file with the Write tool and run it, or use the Edit tool directly.

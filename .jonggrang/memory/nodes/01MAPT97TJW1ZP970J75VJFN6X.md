---
id: 01MAPT97TJW1ZP970J75VJFN6X
kind: gotcha
title: The IDENTITY GUARD hook blocks any Bash command whose text unsets CANDI_SESSION, even a sed editing a YAML file
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: up-default-session
  branch: master
created: 2026-12-25T14:39:36Z
---

Edit e2e files that contain `unset CANDI_SESSION` with the Edit/Write tools, not with sed/python in Bash. Running `jonggrang e2e run` itself is fine.

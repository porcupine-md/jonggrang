---
id: 01MAX9YW8PEQG5PMDEFN3F93QG
kind: gotcha
title: Bash guard denies commands or scripts containing the word 'env'
about:
- crates/**
links: []
supersedes: []
by:
  agent: a53
  task: local-mcp-opencode
  branch: master
created: 2026-12-28T03:09:01Z
---

Even a python edit script whose text mentions env (variable names) is blocked when run via Bash. Use Edit/Write for such changes.

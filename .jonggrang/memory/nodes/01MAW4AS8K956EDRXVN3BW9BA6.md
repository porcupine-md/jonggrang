---
id: 01MAW4AS8K956EDRXVN3BW9BA6
kind: gotcha
title: Hook blocks inline python/sed that mentions .env text, even when editing e2e YAML
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a48
  task: operator-lead-tools-3
  branch: master
created: 2026-12-27T16:11:25Z
---

e2e/36-operator-mcp.yaml contains '.env' strings, so a python heredoc that rewrites it is DENIED by the env-file guard. Edit that YAML with the Edit tool.

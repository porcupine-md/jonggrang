---
id: 01MAME6GS57WB0MDBZCN538V7B
kind: gotcha
title: 'onboard''s Integrations step prints the real $HOME (~/.claude/hooks/...): redact before publishing media'
about:
- scripts/demo/**
- docs/assets/**
links: []
supersedes: []
by:
  agent: a12
  task: readme-quickstart-demo
  branch: master
created: 2026-12-24T16:29:55Z
---

record.sh passes --redact $HOME=~ to frames2cast.py and fails if the home path or login name is still in any frame.

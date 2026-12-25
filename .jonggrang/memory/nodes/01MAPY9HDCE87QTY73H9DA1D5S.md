---
id: 01MAPY9HDCE87QTY73H9DA1D5S
kind: gotcha
title: 'e2e ''expect'' regexes are not multiline: ''^x'' anchors to the whole output'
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

Step output also includes the ledger dump, so use (?m)^ready$ to match a line. When a pane runs a command twice, echo a distinct marker (up2-exit=) so the wait cannot match the first run's leftover screen.

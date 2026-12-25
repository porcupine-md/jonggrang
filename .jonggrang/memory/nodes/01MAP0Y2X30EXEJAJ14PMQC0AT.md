---
id: 01MAP0Y2X30EXEJAJ14PMQC0AT
kind: gotcha
title: 'render-formula.sh must read SHA256SUMS once: callers may pass a pipe like <(gh release download ... -O -)'
about:
- scripts/homebrew/**
links: []
supersedes: []
by:
  agent: a13
  task: release-polish-2
  branch: master
created: 2026-12-25T07:16:36Z
---

A process-substitution pipe can be read only once. The old script ran awk on the file four times, so pipe input failed on the second asset and a `! render | grep -q version` check passed vacuously. test-render.sh now checks pipe input. Also: task gates run under sh, so gates cannot use <(...).

---
id: 01MAQXADAFREH0QF3HRZGB7Q51
kind: gotcha
title: 'security::split_segments cuts at `$(` and `)`: path checks per segment miss `$(echo a)/b` words'
about:
- crates/jg-hook/src/**
links: []
supersedes: []
by:
  agent: a15
  task: bot-core
  branch: master
created: 2026-12-26T00:51:55Z
---

`cat /h/$(echo jonggrang)/bot/x` splits into `cat /h/`, `echo jonggrang`, `/bot/x`. botcreds therefore also checks the whole command's whitespace words before segmenting. Do the same in any new path guard.

---
id: 01MAZQA3Z7JCBSPS6FCH85EDWF
kind: gotcha
title: Children the tunnel daemon spawns must drop CANDI_* and JG_* env, or attach refuses as nested candi
about:
- crates/jg-tunnel/src/**
- crates/jg-cli/src/tunnel/**
links: []
supersedes: []
by:
  agent: a56
  task: sdk-protocol
  branch: master
created: 2026-12-29T01:40:49Z
---

A daemon started from a candi pane leaks CANDI_SESSION etc.; `jonggrang attach` in the term pty then fails with 'nested candi is disabled'. term::serve removes CANDI_* and JG_*; the operator stream removes JG_*.

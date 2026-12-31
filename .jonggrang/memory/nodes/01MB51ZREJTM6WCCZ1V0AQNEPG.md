---
id: 01MB51ZREJTM6WCCZ1V0AQNEPG
kind: gotcha
title: cargo 1.101 target uses build/<pkg>/<hash>/{fingerprint,out,run}; the old .fingerprint/ layout can coexist
about:
- crates/jg-cli/src/clean.rs
- target/**
links: []
supersedes: []
by:
  agent: a77
  task: gate-disk-hygiene
  branch: master
created: 2026-12-31T03:23:36Z
---

Count/prune units in both layouts. `jonggrang clean` judges use by fingerprint FILE atime/mtime (cargo reads them on every freshness check); never use dir atime: listing a dir (the scan itself, ls) bumps it.

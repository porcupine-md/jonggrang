---
id: 01MAW3P54VP7VC990MM9HB3DDM
kind: convention
title: e2e helper scripts live next to the scenarios and run as python3 $E2E_DIR/<script>
about:
- e2e/**
- crates/jg-cli/src/e2e.rs
links: []
supersedes: []
by:
  agent: a48
  task: operator-e2e-2
  branch: master
created: 2026-12-27T16:00:09Z
---

The e2e runner sets E2E_DIR to the scenario file's absolute directory. Use only the python3 stdlib (no pip packages).

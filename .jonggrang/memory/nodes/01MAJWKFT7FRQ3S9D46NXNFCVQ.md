---
id: 01MAJWKFT7FRQ3S9D46NXNFCVQ
kind: gotcha
title: Team::load_or_default on a jonggrang.yaml with only top-level flags falls back to defaults
about:
- crates/jg-cli/src/restale/**
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a12
  task: board-reexec-stale
  branch: master
created: 2026-12-24T02:03:12Z
---

A file containing just `auto_restart_stale: false` does not parse as a team, so tests read true. Append a minimal team (tabs + lead agent), as restale/tests.rs TEAM does.

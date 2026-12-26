---
id: 01MARM0DCGC6TPD54K5BETJ2QB
kind: decision
title: Hook reads jonggrang.yaml keys by line scan; new top-level keys also need a Team field (deny_unknown_fields)
about:
- crates/jg-hook/src/**
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a33
  task: large-read-hint
  branch: master
created: 2026-12-26T07:28:24Z
---

largeread::threshold scans for a top-level `large_read_lines:` line because jg-hook cannot use jg-cli's Team parser. Team is deny_unknown_fields, so any key the hook reads must also be added to crates/jg-cli/src/team.rs or the team file fails to parse.

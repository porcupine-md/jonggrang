---
id: 01MAP2J00VM0K16AMBN0SDB3Z6
kind: module
title: 'doctor: crates/jg-cli/src/doctor.rs, Check {name, level, detail, fix}; exit 1 only on Level::Fail'
about:
- crates/jg-cli/src/doctor.rs
- crates/jg-cli/src/doctor/**
- docs/commands.md
links: []
supersedes: []
by:
  agent: a12
  task: doctor-plus
  branch: master
created: 2026-12-25T07:44:57Z
---

Add new checks as functions returning Check or Vec<Check>, and keep them pure where possible (lease_checks, agent_checks, disk_level, parse_df_avail_kb are unit-tested in doctor/tests.rs). External commands go through run_with_timeout. --report output goes through shorten_home: never put env values in a detail. A missing harness fails only when the team file names it.

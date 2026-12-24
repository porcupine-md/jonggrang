---
id: 01MAK4J8QMC8HFVFNJHY41SRW4
kind: module
title: '`layout reset`: placement/reset.rs, survey() → plan() (pure) → reset(); --dry-run/--json give the plan''s `lines`'
about:
- crates/jg-cli/src/placement/reset.rs
- crates/jg-cli/src/placement/tests.rs
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: a12
  task: layout-reset
  branch: master
created: 2026-12-24T04:22:20Z
---

main.rs routes `layout reset [--dry-run]` before the generic Layout arm (`--dry-run` on any other tab is an error). Plan.lines() is the exact text the candi confirmation shows. Tests drive it through the stateful fake world in placement/tests.rs, which now answers tab.create.

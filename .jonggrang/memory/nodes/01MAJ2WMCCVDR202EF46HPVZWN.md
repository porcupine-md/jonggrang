---
id: 01MAJ2WMCCVDR202EF46HPVZWN
kind: convention
title: Every e2e/*.yaml scenario must list `covers:` globs; a unit test enforces it and that the e2e lane defaults are covered
about:
- e2e/**
- crates/jg-cli/src/e2elane.rs
- crates/jg-core/src/review.rs
links: []
supersedes: []
by:
  agent: a11
  task: e2e-review-lane
  branch: master
created: 2026-12-23T18:33:48Z
---

The e2e review lane runs only scenarios whose covers match a task's touched paths. e2elane::tests::the_source_scenarios_cover_the_lane fails when a scenario has no covers or a default lane path (jg_core::review::E2E_DEFAULT_PATHS) is covered by none. Include the scenario's own yaml in its covers.

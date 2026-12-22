---
id: 01MAFC954CJMANGAHHNYWYNTTB
kind: gotcha
title: team::EXAMPLE's harness comment must list exactly harness::KINDS (a test enforces it)
about:
- crates/jg-cli/src/team.rs
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a7
  task: harness-literals
  branch: master
created: 2026-12-22T17:20:12Z
---

EXAMPLE is a const (written by init, parsed as the default team, used as a const in setup.rs and automate.rs), so it cannot be generated. When a harness becomes available, add it to the `#   harness: a | b` line in crates/jg-cli/src/team.rs or team::tests::example_and_errors_name_every_harness fails.

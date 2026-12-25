---
id: 01MAQ0D52XC3Q3E4ZR2R8TYD27
kind: gotcha
title: A shared hot file you edited can't be lease_release'd until task_done; edit for others instead
about:
- crates/jg-cli/src/main.rs
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a13
  task: github-issue-import
  branch: master
created: 2026-12-25T16:26:36Z
---

lease_release refuses globs your task touched. When others need main.rs or team.rs, apply their lines for them, but only after their module compiles (a `mod x;` without a building x.rs breaks every gate). Check `cargo build` and clippy right after, and back the lines out if they break the build.

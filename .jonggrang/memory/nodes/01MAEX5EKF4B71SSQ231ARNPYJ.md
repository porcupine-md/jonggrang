---
id: 01MAEX5EKF4B71SSQ231ARNPYJ
kind: gotcha
title: rustfmt on main.rs also formats every `mod x;` file it declares
about:
- crates/jg-cli/src/main.rs
- crates/**
links: []
supersedes: []
by:
  agent: worker-1
  task: agent-add-stop
  branch: master
created: 2026-12-22T12:56:02Z
---

`rustfmt crates/jg-cli/src/main.rs` reformatted another task's relayout.rs through `mod relayout;` and tripped LEASE VIOLATION. Format only leaf files you own, or pass `--config skip_children=true` (nightly) / avoid formatting main.rs and lib.rs while others hold sibling modules.

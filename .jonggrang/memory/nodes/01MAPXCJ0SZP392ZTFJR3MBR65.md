---
id: 01MAPXCJ0SZP392ZTFJR3MBR65
kind: gotcha
title: rustfmt on candi/src/client/mod.rs also formats every child module
about:
- candi/**
links: []
supersedes: []
by:
  agent: a12
  task: quote-mouse-agent-panes
  branch: master
created: 2026-12-25T15:33:51Z
---

rustfmt follows out-of-line `mod` declarations, so formatting mod.rs touches files other tasks may lease. Run rustfmt on the leaf files you changed, or `cargo fmt --check` only.

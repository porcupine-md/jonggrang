---
id: 01MAK72EWJ6ZTKJ1N2C6H5BQJ4
kind: gotcha
title: 'Never run rustfmt on crates/jg-cli/src/main.rs: it reformats every child module of the crate'
about:
- crates/jg-cli/src/**
- candi/src/**
links: []
supersedes: []
by:
  agent: a12
  task: restart-agents
  branch: master
created: 2026-12-24T05:06:08Z
---

rustfmt follows `mod x;` declarations, so formatting main.rs (or any file declaring submodules) rewrites ~30 files that are not rustfmt-clean at HEAD, and reorders main.rs's mod lines. Format only leaf files you own, or use `rustfmt --check` on stdin first.

---
id: 01MAK4J8QQB7SEJ5Z8XNDEEC9A
kind: fact
title: compact::turn_off(p, json) undoes compact without printing; compact::is_on(p) reads the state
about:
- crates/jg-cli/src/compact.rs
links: []
supersedes: []
by:
  agent: a12
  task: layout-reset
  branch: master
created: 2026-12-24T04:22:20Z
---

Use them from other commands (layout reset) instead of compact::run("off"), which prints.

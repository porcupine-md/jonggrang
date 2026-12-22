---
id: 01MAET46ZFKAP265RQCTWVXJCB
kind: gotcha
title: syntect's bundled set has no "INI" syntax; ini/cfg/conf/Cargo.lock now map to TOML
about:
- crates/jg-view/src/highlight.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: view-syntax
  branch: master
created: 2026-12-22T12:02:56Z
---

The old alias to "INI" silently found nothing (files showed plain). tsx/jsx still map to JavaScript: the TypeScript grammar misreads JSX tags.

---
id: 01MAG59S82RE7P34KQPKTMRESA
kind: gotcha
title: Interpreter dump followers must name one variable; whole-env accessors (.copy, .items, environb) are dumps
about:
- crates/jg-hook/src/security.rs
links: []
supersedes: []
by:
  agent: a11
  task: env-guard
  branch: master
created: 2026-12-23T00:37:27Z
---

security.rs INTERPRETERS lists followers that make an env token safe. Only add followers that read a single variable ([, .get, .pop). dump_token rejects a match followed by a word char, so a sibling like environb needs its own token entry.

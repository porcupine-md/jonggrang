---
id: 01MAG5SFQ59BZH0109STGYEP5Q
kind: gotcha
title: 'Gate `cargo test -p jg-cli clone` filters by test name: every clone test must have "clone" in its fn name'
about:
- crates/jg-cli/tests/clone.rs
links: []
supersedes: []
by:
  agent: a6
  task: clone-session
  branch: master
created: 2026-12-23T00:46:02Z
---

Integration tests in tests/clone.rs whose name lacks "clone" are silently filtered out by the gate's name filter (0 run, still green).

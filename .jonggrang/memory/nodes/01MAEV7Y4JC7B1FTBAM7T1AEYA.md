---
id: 01MAEV7Y4JC7B1FTBAM7T1AEYA
kind: gotcha
title: cargo fmt -p <crate> reformats files outside your lease and they join your commit
about:
- crates/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t2
  branch: master
created: 2026-12-22T12:22:27Z
---

cargo fmt -p jg-hook rewrote bashwatch.rs (left unformatted by e81c3b8b) and the change was attributed to t2. Prefer `rustfmt <your files>` (or check git status after fmt) so a task commit stays inside its scope.

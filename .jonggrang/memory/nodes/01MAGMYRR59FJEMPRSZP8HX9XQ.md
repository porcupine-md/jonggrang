---
id: 01MAGMYRR59FJEMPRSZP8HX9XQ
kind: gotcha
title: rustfmt on jg-hook/src/lib.rs also reformats every child module (harness/codex.rs)
about:
- crates/jg-hook/**
links: []
supersedes: []
by:
  agent: a6
  task: bashwatch-concurrent-blame
  branch: master
created: 2026-12-23T05:11:04Z
---

rustfmt follows `mod` declarations, so formatting lib.rs rewrote src/harness/codex.rs (not rustfmt-clean at HEAD). Format leaf files only, or check `git status` afterwards and put the untouched files back.

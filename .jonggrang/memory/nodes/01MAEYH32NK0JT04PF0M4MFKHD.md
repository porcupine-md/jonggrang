---
id: 01MAEYH32NK0JT04PF0M4MFKHD
kind: convention
title: Setup prompts take generic BufRead/Write so the interview is unit-testable
about:
- crates/jg-cli/src/globalsetup.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: t3
  branch: master
created: 2026-12-22T13:19:52Z
---

interview/interactive take `impl BufRead` + `impl Write` and are tested with byte cursors; only run() checks for a TTY. Keep new questions in that shape.

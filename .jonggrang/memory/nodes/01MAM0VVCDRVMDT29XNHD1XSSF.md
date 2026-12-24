---
id: 01MAM0VVCDRVMDT29XNHD1XSSF
kind: gotcha
title: 'PTY flood output: the cursor row can hold a half-parsed line; only count complete lines'
about:
- candi/src/persist/restore.rs
- candi/src/server/handoff.rs
links: []
supersedes: []
by:
  agent: a13
  task: candi-timing-flakes
  branch: master
created: 2026-12-24T12:36:54Z
---

A writer that keeps the PTY buffer full makes reader chunks end mid-line, so recent_unwrapped_text can end with `B12` of `B12345`. Parse only lines of the full expected shape (complete_flood_lines in persist/restore.rs tests). Also: pause_handoff_reader(timeout) bounds only the quiesce wait, not the pause; a second pause on the same runtime fails with WouldBlock 'PTY handoff is already in progress'.

---
id: 01MAPWFE216JG1EZF4Y4XK2QY1
kind: gotcha
title: 'Tests that copy the jonggrang debug binary must not use /tmp: it is ~450 MB and /tmp is a quota''d tmpfs'
about:
- crates/**/tests/**
- crates/jg-cli/src/e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: board-reexec-flake
  branch: master
created: 2026-12-25T15:17:56Z
---

board_reexec wrote 2 copies per test x 3 parallel tests into /tmp. With other agents using /tmp, the per-user quota ran out (EDQUOT): the board's ledger emits failed silently and waits timed out, which looked like a load flake. Use tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")) for big files. Load builds for stress tests: CARGO_TARGET_DIR on /home, not the scratchpad in /tmp.

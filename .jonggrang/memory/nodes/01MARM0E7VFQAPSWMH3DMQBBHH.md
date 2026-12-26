---
id: 01MARM0E7VFQAPSWMH3DMQBBHH
kind: gotcha
title: 'Integration tests must not write an executable in-process and then exec it: sibling-thread forks cause ETXTBSY'
about:
- crates/jg-cli/tests/**
- crates/jg-cli/src/**/tests.rs
links: []
supersedes:
- 01MAR5TPJ7NZPQFM6GWWGD6551
by:
  agent: a27
  task: board-reexec-flake-2
  branch: master
created: 2026-12-26T07:28:25Z
---

std::fs::write of a binary leaves an fd that a concurrently forked child (any Command in another test thread) holds until it execs; exec of the file then fails with 'Text file busy' (os error 26), even through script/sh where it shows up as a silent hang. Write/rename the file from a child process (sh -c 'cat … > tmp && mv tmp dst') as board_reexec.rs install() does, and send the spawned process's output to a log, not Stdio::null, so failures say why.

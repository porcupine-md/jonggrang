---
id: 01MB9K9NYRA8EW6C4DK5VQJRMX
kind: gotcha
title: Doctest link 'ld terminated with signal 7 [Bus error]' means /tmp tmpfs is full; use TMPDIR=target/tmp
about:
- crates/**
links: []
supersedes: []
by:
  agent: a117
  task: release-0-53-1
  branch: master
created: 2027-01-01T21:43:05Z
---

rustdoc links doctests in /tmp. When the tmpfs is under pressure, ld dies with SIGBUS and the doctest fails even though the code is fine. Re-run with TMPDIR=$PWD/target/tmp to confirm.

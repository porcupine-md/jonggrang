---
id: 01MB9M61CVTPNSV56KJGYW569T
kind: gotcha
title: Doctest 'ld ... signal 7 [Bus error]' or EDQUOT in tests = /tmp tmpfs full; TMPDIR must stay outside any git repo
about:
- crates/**
links: []
supersedes:
- 01MB9K9NYRA8EW6C4DK5VQJRMX
by:
  agent: a117
  task: release-0-53-1-3
  branch: master
created: 2027-01-01T21:58:34Z
---

rustdoc links doctests in /tmp, and tests create temp dirs there; when the tmpfs quota is full you get ld SIGBUS, 'Disk quota exceeded' or 'sqlite: disk I/O error'. Free /tmp, or point TMPDIR outside the repo (e.g. $HOME/.cache/jonggrang-gate-tmp). Never put TMPDIR under the repo or target/: project/projects root-detection tests and update::tests is_dev_build then fail (8 tests).

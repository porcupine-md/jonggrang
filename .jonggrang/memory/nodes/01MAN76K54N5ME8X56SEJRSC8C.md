---
id: 01MAN76K54N5ME8X56SEJRSC8C
kind: gotcha
title: '`cargo fmt -- <files>` in candi still formats the whole crate'
about:
- candi/**
links: []
supersedes: []
by:
  agent: a12
  task: paste-bare-image-path
  branch: master
created: 2026-12-24T23:46:52Z
---

The file arguments do not limit it. Check git diff afterwards for files outside your lease, or run rustfmt on the single file instead.

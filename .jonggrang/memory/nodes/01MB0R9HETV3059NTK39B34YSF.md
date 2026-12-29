---
id: 01MB0R9HETV3059NTK39B34YSF
kind: convention
title: Rebuild jonggrang.dev from a git-archive snapshot of HEAD plus your own changed files, not the live checkout
about:
- docs/**
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a63
  task: arch-svg-embedded
  branch: master
created: 2026-12-29T11:17:13Z
---

The shared checkout can hold other agents' uncommitted docs edits; build-docs.py would publish them. `git archive HEAD | tar -x -C <scratch>/src`, copy your touched files over, then `python3 tools/build-docs.py <scratch>/src`. The deploy reached the live site in about 50 s.

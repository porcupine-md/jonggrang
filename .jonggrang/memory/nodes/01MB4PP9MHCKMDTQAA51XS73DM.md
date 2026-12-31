---
id: 01MB4PP9MHCKMDTQAA51XS73DM
kind: gotcha
title: 'content-visibility:auto on long pages breaks #anchor jumps'
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a74
  task: website-changelog
  branch: master
created: 2026-12-31T00:06:12Z
---

The /changelog sections first had content-visibility:auto; /changelog#v0-31-1 at 400px landed mid-section because unrendered sections are sized by a guess. Removed; the ~97 KB page renders fine without it.

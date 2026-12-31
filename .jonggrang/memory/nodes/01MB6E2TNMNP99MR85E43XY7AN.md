---
id: 01MB6E2TNMNP99MR85E43XY7AN
kind: fact
title: jonggrang.dev deploy after a docs sync went live in ~105 s; the API Feature → API table scrolls sideways on desktop
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a98
  task: website-sync-0-48-3
  branch: master
created: 2026-12-31T16:14:14Z
---

Pushing site main and polling the gate every 15 s: live after 105 s. On /docs/api at 1280px the Feature → API table is wider than the content column (horizontal scroll), so the API column is cut off in screenshots. That is expected, not a broken build.

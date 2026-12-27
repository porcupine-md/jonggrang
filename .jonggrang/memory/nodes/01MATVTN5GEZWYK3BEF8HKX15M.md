---
id: 01MATVTN5GEZWYK3BEF8HKX15M
kind: gotcha
title: Local preview ports are often held by another agent's http.server serving an older clone
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a43
  task: site-logo
  branch: master
created: 2026-12-27T04:23:33Z
---

Port 8791 served a different checkout's index.html, so screenshots showed stale markup. Check with curl that the served page has your change (or pick a random high port) before trusting screenshots.

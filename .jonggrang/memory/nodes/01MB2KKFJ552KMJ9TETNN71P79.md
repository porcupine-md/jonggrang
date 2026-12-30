---
id: 01MB2KKFJ552KMJ9TETNN71P79
kind: gotcha
title: jonggrang.dev /docs/ (no query) can serve a stale edge copy for minutes after deploy; add ?v=random
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a65
  task: docs-nav-groups
  branch: master
created: 2026-12-30T04:33:45Z
---

After the push, curl showed the new page while an anoa screenshot of https://jonggrang.dev/docs/ still showed the old flat table. Loading /docs/?v=<random> showed the new one. Use a query string to check visually after a deploy.

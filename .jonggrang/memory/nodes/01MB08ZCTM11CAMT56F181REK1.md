---
id: 01MB08ZCTM11CAMT56F181REK1
kind: gotcha
title: 'Website rebuild: new docs/*.md pages must be added to the sidebar lists in jonggrang.dev tools/build-docs.py'
about:
- docs/**
links: []
supersedes: []
by:
  agent: a57
  task: website-docs-sync
  branch: master
created: 2026-12-29T06:49:32Z
---

build-docs.py (in porcupine-md/jonggrang.dev) refuses to run when a docs page is missing from its USING/DEVELOPING lists. Add each new page there, in docs/README.md's order, then run `python3 tools/build-docs.py <jonggrang checkout>`. Cloudflare deploys within ~1 minute of a push to main. Commit there as jonggrang-dev <jonggrang-dev@localhost> (the clone's default git email is personal).

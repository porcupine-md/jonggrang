---
id: 01MASBZYTKDFYJCAJ28EXGJ6BJ
kind: gotcha
title: 'build-docs.py sidebar must list every docs page: themes was missing until site-picker added it'
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a39
  task: site-picker
  branch: master
created: 2026-12-26T14:27:35Z
---

Any new docs/*.md in jonggrang makes tools/build-docs.py exit 'docs pages missing from the sidebar'; add it to USING/DEVELOPING in docs/README.md order. Also: port 8765 is often taken by another agent's preview server; use another port for the local playwright server, and libasound.so.2 can be copied from an older scratchpad's libs/ dir.

---
id: 01MB6JRKFSB0D4Z52Z7ADMGEXN
kind: gotcha
title: 'Comparing live jonggrang.dev docs with HEAD: api/*.json links and README→index show up as diffs; they are expected'
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a98
  task: website-sync-0-48-final-2
  branch: master
created: 2026-12-31T17:36:02Z
---

After undoing the gate's two sed rewrites, build-a-client/protocol/sdk.md still differ: `api/pair-uri-vectors.json` became `../docs/api/...` (the site points links to non-.md files at the GitHub blob), and release.md links README.md as index.md. /docs/README.md returns 404 (it is served as /docs/index.md). These are not stale pages.

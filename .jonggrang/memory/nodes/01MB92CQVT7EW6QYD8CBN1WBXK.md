---
id: 01MB92CQVT7EW6QYD8CBN1WBXK
kind: gotcha
title: index.md on jonggrang.dev hard-codes the operator tool count; recount from the spec on each sync
about:
- .jonggrang/site/**
- docs/architecture.md
links: []
supersedes: []
by:
  agent: a102
  task: website-sync-0-53-3
  branch: master
created: 2027-01-01T16:47:39Z
---

index.md says '--operator`, N tools'. Count len(json['operator']['tools']) in docs/api/jonggrang-api.json (99 at 0.53.0; it said 92). docs/architecture.md in the repo still says 53 tools and is stale. The 0.53.0 deploy went live in ~75 s.

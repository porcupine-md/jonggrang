---
id: 01MB8PS6978AR7DSBR9XR6VERX
kind: gotcha
title: Design notes show as diffs when comparing live jonggrang.dev docs with HEAD after the gate's sed; expected
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a102
  task: website-sync-0-52-5
  branch: master
created: 2027-01-01T13:24:44Z
---

The site rewrites design/*.md links (../peers.md becomes peers.md, ../README.md becomes index.md) and docs/README.md's design/README.md becomes design/index.md. Along with build-a-client/protocol/sdk/release.md these are link rewrites, not stale pages. The 0.52.0 deploy went live in ~75 s.

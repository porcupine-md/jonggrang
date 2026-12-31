---
id: 01MB5JKZX7D8PNJG1N96S9PBN3
kind: gotcha
title: anoa screenshot --full paints only the first viewport; scroll to a diagram and take a viewport shot
about:
- .jonggrang/site/**
- docs/img/**
links: []
supersedes: []
by:
  agent: a81
  task: website-sync-peers
  branch: master
created: 2026-12-31T08:14:16Z
---

On jonggrang.dev docs pages anoa's --full capture left everything below the first screen blank though every img had naturalWidth>0. To check a diagram renders: anoa eval "document.querySelector('img[src*=NAME]').scrollIntoView()" then plain anoa screenshot. Checking Array.from(document.images).map(i=>i.naturalWidth) is a quick load check.

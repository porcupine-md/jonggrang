---
id: 01MAN4NZZ182YJX6VQRS49WVGG
kind: gotcha
title: agg's monokai renders color 8 (candi and onboard box borders) almost invisible; pass a custom palette
about:
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a6
  task: anim-onboard-remote
  branch: master
created: 2026-12-24T23:02:51Z
---

Use --theme with 18 hex values, monokai with color 8 lightened to 8f8a75. Also: the image viewer's downscaling hides 1px borders, so measure pixels before deciding a column is missing.

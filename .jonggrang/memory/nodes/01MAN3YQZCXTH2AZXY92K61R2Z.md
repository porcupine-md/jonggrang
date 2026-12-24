---
id: 01MAN3YQZCXTH2AZXY92K61R2Z
kind: gotcha
title: 'To inspect an agg GIF with Pillow, alpha-composite the frames: agg writes delta frames'
about:
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a13
  task: anim-files-teams
  branch: master
created: 2026-12-24T22:50:09Z
---

Saving im.seek(i) frames directly shows stale or partial screens (e.g. a prompt that is no longer there). Composite each frame onto a running RGBA canvas before saving a PNG to look at.

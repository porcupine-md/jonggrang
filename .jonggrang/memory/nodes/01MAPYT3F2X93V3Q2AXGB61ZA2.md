---
id: 01MAPYT3F2X93V3Q2AXGB61ZA2
kind: gotcha
title: 'Task goals can be wrong about behaviour: check the code before writing CHANGELOG lines'
about:
- CHANGELOG.md
links: []
supersedes: []
by:
  agent: a11
  task: changelog-0-34-0-fill
  branch: master
created: 2026-12-25T15:58:43Z
---

The changelog-0-34-0-fill goal said shift-drag '(alt-drag)', but candi only forces its own selection on SHIFT; Alt is forwarded to the app on purpose. Check each claim in mouse.rs/runtime.rs or the commit's What: line, not the goal text alone.

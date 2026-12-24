---
id: 01MAN3YQZ9N33X00XZ3TWY6X22
kind: gotcha
title: 'Demo films with a real claude lead are not deterministic: the lead plans tasks and runs agent add on its own'
about:
- scripts/demo/**
- docs/teams.md
links: []
supersedes: []
by:
  agent: a13
  task: anim-files-teams
  branch: master
created: 2026-12-24T22:50:09Z
---

On an empty board a real claude lead invents tasks for the demo project and adds workers within ~20s. For films of agent add/stop or team apply, drop the lead from jonggrang.yaml (zero leads is valid: 'at most one lead'). `up --lead none --no-start` still writes a lead entry, so remove it from the file by hand.

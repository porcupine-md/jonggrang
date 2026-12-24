---
id: 01MAN4NZZ2PSMA7Q56Q7QTKCP6
kind: gotcha
title: A stopped remote team session restarts without agents while `up` says the team is running
about:
- scripts/demo/**
- docs/remote.md
links: []
supersedes: []
by:
  agent: a6
  task: anim-onboard-remote
  branch: master
created: 2026-12-24T23:02:51Z
---

For repeatable recordings, stop and delete the candi session (jonggrang runtime session stop/delete) and recreate the project dir before each `jonggrang up --no-interactive`. Queue the demo task right after up returns so the worker is busy on camera. If it is queued before up, it is done before you attach.

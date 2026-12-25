---
id: 01MAPVM3AKAMRHAMQSKQYKG2VX
kind: gotcha
title: 'e2e: a step that creates a named session needs its own teardown stop'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: drop-new-session-flag
  branch: master
created: 2026-12-25T15:03:01Z
---

`jonggrang runtime server stop` stops only the default session. Add `jonggrang runtime --session NAME server stop` to teardown for every extra session a scenario creates (see e2e/28-up-default-session.yaml).

---
id: 01MB0H53QHXHB0YDQY6FBB25RF
kind: gotcha
title: In a sandbox host, events_wait fails (no candi) and projects_list is empty
about:
- sdk/**
links: []
supersedes: []
by:
  agent: a62
  task: sdk-python
  branch: master
created: 2026-12-29T09:12:28Z
---

The operator's events_wait needs a running candi socket, so without one it returns isError 'candi is not running'. projects_list reads the opened-projects registry, which is empty in a fresh HOME. Board tools (task_add/task_get/task_list/team_status) do work on a temp git repo with a bare .jonggrang/ dir. task_get takes `id`, not `task`.

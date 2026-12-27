---
id: 01MAV203H3N8D8BDR3RRMRAP98
kind: gotcha
title: Opening an existing clone runs up again via a transient loading space named after the repo
about:
- e2e/34-project-picker.yaml
links: []
supersedes: []
by:
  agent: a45
  task: picker-clone-e2e
  branch: master
created: 2026-12-27T06:11:23Z
---

After the second open, workspace.list briefly has both 'hello' and 'jonggrang:hello'; check the one-space count with a wait, not a run.

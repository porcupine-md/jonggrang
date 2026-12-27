---
id: 01MAV203H1Y1BQPN1AXPBDMB69
kind: gotcha
title: Clone picker hint shows ~/workspaces fallback until the server's dry-run answers; wait for an absolute path
about:
- e2e/34-project-picker.yaml
- candi/src/client/shell/project_picker.rs
links: []
supersedes: []
by:
  agent: a45
  task: picker-clone-e2e
  branch: master
created: 2026-12-27T06:11:23Z
---

The dim 'clones into …' line falls back to the client's ~/workspaces before `projects clone --dry-run` answers (debounced). In e2e wait for 'clones into /\S*hello' (sandbox paths are outside $HOME) before screenshots, else the shot and the check show the fallback.

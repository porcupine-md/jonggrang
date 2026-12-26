---
id: 01MATBGZG8V33NEMCEZGJRRF6R
kind: gotcha
title: 'Picker: esc from Browse/New keeps the cursor on that fixed row; reopen the picker before navigating by row count'
about:
- e2e/34-project-picker.yaml
- candi/src/client/shell/project_picker.rs
links: []
supersedes: []
by:
  agent: a40
  task: picker-real-e2e
  branch: master
created: 2026-12-26T23:38:39Z
---

In e2e, after esc back from Browse folder… the list cursor stays on Browse, so 'Up Up' lands on a recent project, not New project…. Close (esc esc) and reopen with ctrl+b N, then wait for Recent before counting rows from the top.

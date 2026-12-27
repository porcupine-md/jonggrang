---
id: 01MAV0215YM5AKX9PJN2S16MB4
kind: gotcha
title: Adding a picker fixed row shifts e2e/34-project-picker.yaml's Up-count navigation
about:
- e2e/34-project-picker.yaml
- candi/src/client/shell/project_picker.rs
links: []
supersedes: []
by:
  agent: a45
  task: picker-clone
  branch: master
created: 2026-12-27T05:37:29Z
---

The e2e reaches rows by pressing Up from the top, which wraps to the bottom. The rows from the bottom are now Empty shell (1), Clone from git… (2), New project… (3), Browse folder… (4). Update the Up counts and the expect regexes whenever FixedRow::ALL changes.

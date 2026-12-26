---
id: 01MAS4W550HH2AC9GPNY6PVBRW
kind: decision
title: Picker opens a project via a placeholder space that is closed (not adopted) once up's team space is focused
about:
- candi/src/client/shell/project_picker.rs
- candi/src/client/shell/project_picker/**
- docs/sessions.md
links: []
supersedes: []
by:
  agent: a36
  task: picker-up
  branch: master
created: 2026-12-26T12:23:11Z
---

up builds its own space (tabs, layout, board) from jonggrang.yaml; adopting a placeholder needs a new up flag. Success parses `✔ workspace <id>` from up's stdout, fallback label `jonggrang:<name>`.

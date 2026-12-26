---
id: 01MAS7TJRJ3HN6AGSM9TZKAZTT
kind: gotcha
title: 'Picker-started `up` waits 90s settle per fake agent: e2e steps after a picker open need ~150s timeouts'
about:
- e2e/**
- candi/src/client/shell/project_picker/**
links: []
supersedes: []
by:
  agent: a36
  task: picker-e2e
  branch: master
created: 2026-12-26T13:14:45Z
---

candi's picker runs `jonggrang up --session S --no-interactive` (project_picker/up.rs up_args) with no --settle-secs; the e2e fake never reports ready in candi, so the loading screen stays up for the hidden default settle_secs=90 per agent. Keep teams to the lead alone (reviewer none) and allow 150s.

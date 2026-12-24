---
id: 01MAME6GS3NWXKVF7142MYGP04
kind: gotcha
title: '`jonggrang up` run outside candi starts the team but does not attach; type `jonggrang attach` after it'
about:
- scripts/demo/**
- README.md
links: []
supersedes: []
by:
  agent: a12
  task: readme-quickstart-demo
  branch: master
created: 2026-12-24T16:29:55Z
---

In a plain terminal (e.g. a tmux pane) up prints the started panes and returns to the prompt. With fake agents it waits up to 90s for the lead to be ready unless --settle-secs is given.

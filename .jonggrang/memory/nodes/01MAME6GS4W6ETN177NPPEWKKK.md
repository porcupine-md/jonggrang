---
id: 01MAME6GS4W6ETN177NPPEWKKK
kind: gotcha
title: tmux send-keys -l ';' is eaten as a command separator; send '\;'
about:
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a12
  task: readme-quickstart-demo
  branch: master
created: 2026-12-24T16:29:55Z
---

record.sh types commands char by char; a bare ';' vanished and `clear; cd …` became `clear cd …`.

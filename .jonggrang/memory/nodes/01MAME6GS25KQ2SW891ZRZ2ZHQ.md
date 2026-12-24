---
id: 01MAME6GS25KQ2SW891ZRZ2ZHQ
kind: gotcha
title: 'candi auto-compacts below 140x35: a demo/test terminal smaller than that hides workers and moves the board'
about:
- scripts/demo/**
- e2e/**
links: []
supersedes: []
by:
  agent: a12
  task: readme-quickstart-demo
  branch: master
created: 2026-12-24T16:29:55Z
---

candi's auto_compact_width/height defaults (140/35) turn compact mode on for small clients (compact.on event with agent null). scripts/demo/record.sh films at 144x38 for that reason.

---
id: 01MB2KD1XTKVTA1Y559M2EDRJ7
kind: gotcha
title: 'anoa headless: check the port is free first; screenshot --port talks to whatever browser listens there'
about:
- docs/img/**
links: []
supersedes: []
by:
  agent: a64
  task: architecture-refresh
  branch: master
created: 2026-12-30T04:30:14Z
---

`anoa --headless --port N` exits with 'cannot listen' when another agent's anoa holds N, and a following `anoa screenshot --port N` then screenshots THAT agent's browser. Pick a free port first (ss -ltn | grep :N) and pass --port after the subcommand: `anoa screenshot --port N out.png`.

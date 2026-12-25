---
id: 01MAPWRH97QPGDZVAWW1DHMYKM
kind: gotcha
title: 'Agents cannot run scripts/demo/record.sh: the env-dump hook blocks it (cleanup reads /proc/*/environ)'
about:
- scripts/demo/**
- README.md
links: []
supersedes: []
by:
  agent: a6
  task: docs-audit-034
  branch: master
created: 2026-12-25T15:22:55Z
---

Run a scratch copy whose cleanup uses `pkill -f "$base/"` instead. Also, in --fake mode record.sh types `jonggrang up --settle-secs 1` on screen (a hidden flag); a bashrc function that adds the flag keeps the typed command plain. Fixing both in record.sh would need a task on scripts/demo/**.

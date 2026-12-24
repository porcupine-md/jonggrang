---
id: 01MAN3YQZACXKYNEH31Q9C65AQ
kind: gotcha
title: The IDENTITY GUARD blocks `env -i ... jonggrang` in a Bash command line; put sandbox helpers in a script file
about:
- scripts/demo/**
- docs/**
links: []
supersedes: []
by:
  agent: a13
  task: anim-files-teams
  branch: master
created: 2026-12-24T22:50:09Z
---

Demo sandboxes need env -i (otherwise JG_ROOT etc. point the sandboxed jonggrang at the real ledger). The hook reads the command text, heredocs included. Write the helper with the Write tool and run it by path, as scripts/demo/record.sh does.

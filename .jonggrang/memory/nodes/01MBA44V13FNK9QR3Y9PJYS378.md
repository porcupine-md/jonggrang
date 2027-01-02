---
id: 01MBA44V13FNK9QR3Y9PJYS378
kind: gotcha
title: 'Debug jonggrang: candi server uses ~/.config/candi-dev, jg-runtime/operator uses ~/.config/candi'
about:
- crates/jg-runtime/src/**
- e2e/**
- candi/src/server/**
links: []
supersedes: []
by:
  agent: a119
  task: operator-no-geometry-claim-3
  branch: master
created: 2027-01-02T02:37:32Z
---

To point a debug `jonggrang mcp --operator --session X` at a debug candi server, set XDG_CONFIG_HOME=<scratch>/xdg for both and symlink <scratch>/xdg/candi/sessions -> <scratch>/xdg/candi-dev/sessions. This also keeps the test fully away from the user's sessions. Never kill processes with `pgrep -f <pattern>` in the same bash command: the pattern matches the shell itself and kills it.

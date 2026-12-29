---
id: 01MAZPE4MZXSS94P6MCJ2BHBNA
kind: convention
title: 'Tunnel e2e: host = sandbox XDG dirs, client = `env $C` (XDG_CONFIG_HOME/XDG_RUNTIME_DIR under $E2E_SANDBOX/client,/crun)'
about:
- e2e/37-tunnel.yaml
- crates/jg-cli/src/tunnel/**
- crates/jg-tunnel/**
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-e2e
  branch: master
created: 2026-12-29T01:25:32Z
---

e2e/37-tunnel.yaml runs both sides locally with `tunnel up --no-relay`; pair runs under script(1) fed from a fifo (approval needs a tty), attach in a private tmux. ssh-shim argv joins words like ssh: pass a quoted arg as "'echo x'" and avoid $ (it turns the command into a shell, refused for control). tunnel JSON output keys are alphabetical (serde), so order regexes accordingly.

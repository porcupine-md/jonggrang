---
id: 01MAW1NEP0ZME85PY8E1WP6QJB
kind: gotcha
title: 'Debug-build `up` with -s <new session> fails: the server uses ~/.config/candi-dev, the client looks in ~/.config/candi'
about:
- crates/jg-cli/src/orchestrate.rs
- crates/jg-runtime/**
links: []
supersedes: []
by:
  agent: a47
  task: claude-trust
  branch: master
created: 2026-12-27T15:24:49Z
---

To reproduce `up` in a scratch session from an agent pane, use the installed release binary (`jonggrang up --root <scratch> -s <name> --no-interactive`, Bash sandbox disabled for socket access), then `jonggrang down --root <scratch> --yes`. Raw `jonggrang runtime` commands are blocked for agents.

---
id: 01MAK5CHG0D3ATAB4K0M7EBS3G
kind: decision
title: '`jonggrang init` is gone; `up --no-start` (setup::set_up) is the scripted project set-up'
about:
- crates/jg-cli/src/setup.rs
- crates/jg-cli/src/onboard/up.rs
- e2e/**
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: a12
  task: remove-init-2
  branch: master
created: 2026-12-24T04:36:41Z
---

Use `jonggrang up --no-start --no-interactive --agents K --lead S --reviewer S|none --workers N --no-files --no-git [--max-agents N] [--placement P]` in e2e and tests where `init` was used. It prints init's old report (`--json`: root, bin, agents, created, written, removed, team_file, team_changed, backup, integration). Plain `up` and `task add/import` still set a fresh project up by themselves (setup::auto_init_with).

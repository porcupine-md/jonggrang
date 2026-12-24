---
id: 01MAK3QS5T2FTD5SESMRBH0QQN
kind: decision
title: A first-run Default choice is remembered as ledger meta `up.team = default`; no jonggrang.yaml is written
about:
- crates/jg-cli/src/onboard/up.rs
- crates/jg-cli/src/setup.rs
links: []
supersedes: []
by:
  agent: a12
  task: up-wizard-2
  branch: master
created: 2026-12-24T04:07:52Z
---

So later `up`s skip the wizard (has_file || chose_default). `up --setup` reopens it. auto_init_with(..., team_example=false) is what keeps the example team file out on that path.

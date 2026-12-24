---
id: 01MAEY5Y3R2VBTG84B6A9NH3SV
kind: gotcha
title: SKILL.md is capped at 160 lines by skill.rs main_playbook_stays_short_and_topics_resolve
about:
- crates/jg-cli/assets/skill/**
links: []
supersedes: []
by:
  agent: worker-1
  task: team-release
  branch: master
created: 2026-12-22T13:13:47Z
---

Put role-specific detail in topic files (lead.md, cli.md, hooks.md) and keep SKILL.md additions terse; the cap fails `cargo test -p jg-cli`. Team sizing / agent_add/stop/rename usage lives in lead.md.

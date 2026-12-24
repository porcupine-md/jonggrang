---
id: 01MAG5SZN2FZAWEX63W4WCQQBZ
kind: decision
title: Agent panes blank secret-looking env vars at spawn (VAR=""), allow-listed per harness
about:
- crates/jg-cli/src/orchestrate.rs
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a11
  task: env-scrub
  branch: master
created: 2026-12-23T00:46:18Z
---

orchestrate::agent_launch appends scrub_env(kind, team.env_passthrough, names) to AgentLaunch.env. Harness auth keys live in Spec::env_allow (harness/mod.rs; PROVIDER_KEYS for pi/opencode). A new harness must list its auth keys there, or its agents start without credentials.

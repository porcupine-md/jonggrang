---
id: 01MAG597AS3PKXVVPY5P813F3X
kind: convention
title: 'Hooks + MCP reach agents at launch: Spec.strategies, harness::launch, orchestrate::agent_launch'
about:
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/agentcmd.rs
links: []
supersedes: []
by:
  agent: a6
  task: hook-launch
  branch: master
created: 2026-12-23T00:37:09Z
---

Each harness lists Strategy::Flags/Env/ProjectFiles in order; harness::launch writes generated files only under .jonggrang/launch/<kind>/ and returns args + pane env. Every spawn must go through orchestrate::agent_launch (args) and pass its env to pane_spec/spawn_member; agent_args alone (test-only now) lacks the hooks. A new harness = its module + strategies + installed().

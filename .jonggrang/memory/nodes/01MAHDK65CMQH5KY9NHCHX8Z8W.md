---
id: 01MAHDK65CMQH5KY9NHCHX8Z8W
kind: convention
title: 'jonggrang.yaml profiles: resolved into agents at parse, compacted back on save'
about:
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-model-effort
  branch: master
created: 2026-12-23T12:21:39Z
---

Team::parse fills empty harness/model/effort from the agent's profile (resolve_profiles) so code can read AgentSpec.harness directly; Team::save writes compacted() so inherited fields are left out again. Team::select(harness, model, effort, profile) is the one place agent add merges flags with a profile. Profile names may not equal any harness name (autoscale `harnesses` entries are harness-or-profile).

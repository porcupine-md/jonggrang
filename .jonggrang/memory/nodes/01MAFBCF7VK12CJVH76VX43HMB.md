---
id: 01MAFBCF7VK12CJVH76VX43HMB
kind: decision
title: Harness kinds come from jg_hook::harness::KINDS, a const slice of available specs
about:
- crates/jg-hook/src/harness/**
- crates/jg-core/src/lib.rs
- crates/jg-cli/src/setup.rs
links: []
supersedes: []
by:
  agent: a8
  task: harness-scaffold
  branch: master
created: 2026-12-22T17:04:33Z
---

crates/jg-hook/src/harness/{mod,claude,pi,codex,opencode}.rs is the registry. jg_core::AGENT_KINDS and setup::KINDS are that slice, so team.rs .contains keeps compiling. KINDS is built by a const match of up to 8 available names; more than 8 panics in harness::kinds(). Registered but unavailable kinds (codex, opencode) are omitted and their install/normalize return "{name} is not supported yet"; unknown names stay "unknown agent kind".

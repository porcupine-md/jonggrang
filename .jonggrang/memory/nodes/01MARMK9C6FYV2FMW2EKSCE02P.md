---
id: 01MARMK9C6FYV2FMW2EKSCE02P
kind: gotcha
title: A new MCP tool needs a pi_fallback arm in jg-cli skill.rs unless the Pi extension registers it
about:
- crates/jg-mcp/src/**
- crates/jg-cli/src/skill.rs
links: []
supersedes: []
by:
  agent: a31
  task: context-checkpoint
  branch: master
created: 2026-12-26T07:38:43Z
---

Otherwise the generated tools topic quotes `jonggrang --help`, and skill::tests::quoted_commands_exist fails cargo test -p jg-cli.

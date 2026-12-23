---
id: 01MAGJPJ82FCZ8VTRRX7M3CQ4C
kind: gotcha
title: SKILL.md is capped at 160 lines by a jg-cli test
about:
- crates/jg-cli/assets/skill/SKILL.md
links: []
supersedes: []
by:
  agent: a6
  task: stale-binary
  branch: master
created: 2026-12-23T04:31:38Z
---

crates/jg-cli/src/skill.rs main_playbook_stays_short_and_topics_resolve asserts SKILL.md has at most 160 lines, and it is at the cap. Adding a line means folding or removing another, and running `cargo test -p jg-cli skill` (it is not in jg-mcp gates).

---
id: 01MAF50DK1RFKJTZ6ZKD21DHJ5
kind: gotcha
title: Every new MCP tool must be named in SKILL.md (max 160 lines) and have a pi_fallback in skill.rs
about:
- crates/jg-cli/assets/skill/SKILL.md
- crates/jg-cli/src/skill.rs
- crates/jg-mcp/src/tools_*.rs
links: []
supersedes: []
by:
  agent: a2
  task: review-flow
  branch: master
created: 2026-12-22T15:13:06Z
---

skill::tests::every_tool_is_documented needs `name` in SKILL.md and a tools-topic entry. Without a Pi tool, pi_fallback's default quotes `jonggrang --help`, which quoted_commands_exist rejects (clap treats --help as an error). SKILL.md is capped at 160 lines by main_playbook_stays_short_and_topics_resolve and is at 159; review/agent/lease tools are squeezed into the Gate bullet and combined table rows, waiting for ab-release to rewrite the docs. Feature gates that skip `cargo test -p jg-cli` let this slip.

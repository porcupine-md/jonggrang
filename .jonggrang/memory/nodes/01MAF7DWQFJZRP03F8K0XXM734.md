---
id: 01MAF7DWQFJZRP03F8K0XXM734
kind: gotcha
title: Playbook text lives in assets/skill/*.md; SKILL.md is at 159/160 lines and its tests parse every quoted command
about:
- crates/jg-cli/src/skill.rs
- crates/jg-cli/assets/skill/**
links: []
supersedes: []
by:
  agent: a5
  task: ab-release
  branch: master
created: 2026-12-22T15:55:25Z
---

skill.rs include_str!s crates/jg-cli/assets/skill/{SKILL,lead,cli,hooks,memory}.md; edit those, not skill.rs. SKILL.md is capped at 160 lines by main_playbook_stays_short_and_topics_resolve (now 159). every_tool_is_documented needs every MCP tool name and every Pi jg_ tool in SKILL.md in backticks. quoted_commands_exist runs every `jonggrang …` in backticks in any topic through clap: write real commands, or include `[`, `|`, `<` or a trailing `…` to skip. hook_messages_are_real checks hooks.md quotes against the hook sources.

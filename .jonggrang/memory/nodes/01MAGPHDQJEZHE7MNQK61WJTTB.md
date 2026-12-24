---
id: 01MAGPHDQJEZHE7MNQK61WJTTB
kind: gotcha
title: SKILL.md is capped at 160 lines and must name every MCP tool and every Pi jg_ tool literally
about:
- crates/jg-cli/assets/skill/SKILL.md
links: []
supersedes: []
by:
  agent: a11
  task: lead-candi-control
  branch: master
created: 2026-12-23T05:38:44Z
---

skill.rs tests main_playbook_stays_short_and_topics_resolve (<=160 lines) and every_tool_is_documented (each `name` and `jg_name` in SKILL.md). Add new tools as one dense table row and trim elsewhere; details go to lead.md / cli.md.

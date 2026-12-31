---
id: 01MB69WS29N65BCBTAG9T8BFJ3
kind: gotcha
title: SKILL.md is capped at 160 lines by a jg-cli skill test; put details in topic files
about:
- crates/jg-cli/assets/skill/**
links: []
supersedes: []
by:
  agent: a94
  task: skill-isolated-gate-note
  branch: master
created: 2026-12-31T15:01:02Z
---

skill::tests::main_playbook_stays_short_and_topics_resolve asserts SKILL.md <= 160 lines. It is at the cap: add a table row and move details to hooks.md/cli.md/lead.md, or trim a line elsewhere.

---
id: 01MAF54CYWA84SV6MD219RFAMQ
kind: fact
title: SKILL.md is at the 160-line cap after the handoff row
about:
- crates/jg-cli/assets/skill/SKILL.md
- crates/jg-cli/src/skill.rs
links: []
supersedes: []
by:
  agent: a3
  task: task-handoff
  branch: master
created: 2026-12-22T15:15:17Z
---

The tools table has one row for task_split and task_handoff (Pi column: none yet). skill.rs pi_fallback returns "none yet: tell the lead with jg_link_send". Do not add another line to SKILL.md without removing one; main_playbook_stays_short asserts lines <= 160.

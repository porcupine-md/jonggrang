---
id: 01MAPNCMYV7PX8H16MFN116JF9
kind: gotcha
title: SKILL.md has a hard 160-line limit (skill::tests::main_playbook_stays_short_and_topics_resolve)
about:
- crates/jg-cli/assets/skill/**
links: []
supersedes: []
by:
  agent: a13
  task: e2e-pi-lead
  branch: master
created: 2026-12-25T13:14:05Z
---

Adding even two lines to crates/jg-cli/assets/skill/SKILL.md fails cargo test -p jg-cli. Put role-specific rules in the topic files (lead.md etc.) instead.

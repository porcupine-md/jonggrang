---
id: 01MAQ4AYYT6WSE1BRD17EXK7BY
kind: convention
title: '`--no-files` drops every viewer tab kind: files, changes and issues'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/wizard.rs
- crates/jg-cli/src/placement*
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: issues-tab
  branch: master
created: 2026-12-25T17:35:19Z
---

Team::without_files and the wizard's no_files both drop Issues too, so minimal e2e teams (--no-files --no-git) keep exact tab lists. A new viewer tab kind should follow, and be added to placement sort, orchestrate view mapping, placement/reset viewer_tabs and wizard Answers.

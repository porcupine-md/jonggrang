---
id: 01MAQ0EA7AMJWC6TWSZZZ0NABR
kind: convention
title: 'Revert commits carry `Jonggrang-Reverts: <id>`, never `Jonggrang-Task:`'
about:
- crates/jg-cli/src/task/revert.rs
- crates/jg-cli/src/security.rs
- crates/jg-view/src/changes.rs
links: []
supersedes: []
by:
  agent: a6
  task: task-revert
  branch: master
created: 2026-12-25T16:27:14Z
---

security::task_commits / diff find task commits by the Jonggrang-Task trailer. A revert commit with that trailer would show up in `diff tN` and make a second revert revert the revert.

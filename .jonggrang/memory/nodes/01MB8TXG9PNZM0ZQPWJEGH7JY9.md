---
id: 01MB8TXG9PNZM0ZQPWJEGH7JY9
kind: fact
title: '`up --yolo` is a real flag again: it drops an --ask kept from the last `up` (kept until `down`)'
about:
- crates/jg-cli/src/orchestrate.rs
- docs/security.md
links: []
supersedes: []
by:
  agent: a102
  task: ask-survives-restart
  branch: master
created: 2027-01-01T14:37:00Z
---

`up` without --ask on a team whose team.permission is `ask` (a dead or restored session never taken down) keeps asking and prints a note. --yolo conflicts with --ask.

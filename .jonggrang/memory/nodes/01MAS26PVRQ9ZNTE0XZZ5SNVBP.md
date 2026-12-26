---
id: 01MAS26PVRQ9ZNTE0XZZ5SNVBP
kind: gotcha
title: projects.rs functions take the list file as a parameter so tests never touch ~/.config
about:
- crates/jg-cli/src/projects.rs
links: []
supersedes: []
by:
  agent: a36
  task: recent-projects
  branch: master
created: 2026-12-26T11:36:31Z
---

record_in/list_in/forget_in/record_up_in take `file`; only record()/run() resolve the real path via global_path(). Tests use a tempdir file and a FakeCandi socket in runtime.json for running detection. Keep new tests that way: jg-cli tests never set HOME/XDG env vars.

---
id: 01MAQ0WG2AX2KJ2XDQSN3JVEDC
kind: convention
title: 'Hot shared file (main.rs, team.rs, tui.rs, README index): edit it, then hand it off at once'
about:
- crates/jg-cli/src/main.rs
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/engine.rs
- README.md
- docs/README.md
links: []
supersedes: []
by:
  agent: a11
  task: hot-file-patch-handoff
  branch: master
created: 2026-12-25T16:34:59Z
---

Make your one-line edit, then call lease_release {glob: <file>, commit: true}, so the next task can edit it and your gate does not run over their WIP. Keep the edit self-contained (it must compile on its own), because the partial commit lands before your task is done.

---
id: 01MAPN50ZZJZJYFHAT93M1EQ35
kind: decision
title: Board `d` jumps to the changes tab through .jonggrang/changes-select
about:
- crates/jg-cli/src/files.rs
- crates/jg-cli/src/tui.rs
- crates/jg-view/src/changesview.rs
links: []
supersedes: []
by:
  agent: a6
  task: changes-tab
  branch: master
created: 2026-12-25T13:09:55Z
---

files::show_task_changes writes the task id and focuses or creates the changes tab. Only viewers started with --changes (Opts.select_file) read and delete the file, in poll_changes_request. Outside the candi session the board keeps its in-board diff.

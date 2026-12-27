---
id: 01MAWWJSJJ13RWK55H8V3SRXR7
kind: convention
title: Viewer panes record their launch command in ledger meta pane.launch:<pane_id>
about:
- crates/jg-cli/src/files.rs
- crates/jg-cli/src/agentcmd/revive.rs
links: []
supersedes: []
by:
  agent: a50
  task: agent-revive
  branch: master
created: 2026-12-27T23:15:13Z
---

files.rs open_view_tab calls agentcmd::record_pane_launch so agent restart --pane can rerun it. The board needs no record (runtime.json board_pane, command exec <exe> board). New jonggrang-started pane kinds must record theirs.

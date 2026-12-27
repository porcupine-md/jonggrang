---
id: 01MAWXF0KCEJS97VT219TT361M
kind: decision
title: 'A dry-run plan with `confirm: false` runs right away in candi''s preview_finished (no dialog)'
about:
- candi/src/client/shell/jonggrang.rs
- crates/jg-cli/src/agentcmd/revive.rs
links: []
supersedes: []
by:
  agent: a50
  task: t17
  branch: master
created: 2026-12-27T23:30:38Z
---

JonggrangConfirm previews whose JSON has confirm:false (agent restart --pane on a pane that is already back to a shell) call run_jonggrang_confirm directly. Other plans never emit `confirm`, so they still show the dialog.

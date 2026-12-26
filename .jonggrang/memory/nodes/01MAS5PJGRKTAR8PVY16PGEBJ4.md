---
id: 01MAS5PJGRKTAR8PVY16PGEBJ4
kind: gotcha
title: JonggrangConfirm.preview_args drops `--yes`; switch_to makes the confirmed job a MoveSession
about:
- candi/src/client/shell/jonggrang.rs
- candi/src/api/schema/jonggrang.rs
links: []
supersedes: []
by:
  agent: a36
  task: move-session
  branch: master
created: 2026-12-26T12:37:36Z
---

Confirmed args may carry --yes (session move) but the --dry-run preview must not, or the server allowlist rejects it. A confirm with switch_to Some(S) runs as JonggrangPurpose::MoveSession and sets pending_session_switch on success.

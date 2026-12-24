---
id: 01MAF11A6XMSC3BCJWD1CSCTRN
kind: decision
title: candi show-board is prefix+a; jonggrang pane-menu items live in client/shell/jonggrang.rs
about:
- candi/src/client/shell/**
- candi/src/config/**
- candi/src/protocol/wire.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: t4
  branch: master
created: 2026-12-22T14:03:41Z
---

Show board focuses a pane labeled "board" or titled "board"/"board …" (preferring the same workspace). Otherwise it splits the focused pane right at 0.64 in the project root (PendingEndpointKind::BoardSplit). The split response then labels the new pane "board" and sends `<current_exe> board` + Enter. The jonggrang menu items appear only when the pane's cwd has .jonggrang/ above it. Agent commands go through ClientShellAction::RunJonggrang (detached current_exe in the project root), using the candi agent name, which may carry a project prefix. ClientShellPane gained `title` with #[serde(default)]: endpoint snapshots are JSON and must stay compatible.

---
id: 01MAF9Q1XWH4SHCTJ29EQHTHGJ
kind: gotcha
title: Hidden-agent menu names are not only snapshot.agents
about:
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a8
  task: t8
  branch: master
created: 2026-12-22T16:35:22Z
---

hidden_agents() lists panes in any workspace's hidden tab. Name order: detected agent name, pane label, title before ' · ', then the ledger row for that pane_id. Ledger rows are also added when the snapshot has no pane. read_ledger_hidden spawns `jonggrang --root <root> --json agent list` only if current_exe's file name starts with jonggrang; unit tests pass LedgerHidden to hidden_agents_with. A pane with no cwd inherits the single project of its workspace, so the board pane still gets the menu.

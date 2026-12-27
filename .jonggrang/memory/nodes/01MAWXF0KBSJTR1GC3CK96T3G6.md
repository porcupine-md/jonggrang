---
id: 01MAWXF0KBSJTR1GC3CK96T3G6
kind: convention
title: candi jonggrang_ledgers keeps every `agent list` row (LedgerAgent); filter by .hidden for hidden lists
about:
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a50
  task: t17
  branch: master
created: 2026-12-27T23:30:38Z
---

It used to keep only hidden rows. Restart pane uses non-gone rows (pane_id, kind == claude for resume) to spot agent panes candi no longer reports because their harness quit. Skip gone rows: their pane ids may be stale.

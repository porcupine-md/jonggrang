---
id: 01MAPWFE22KN2QCTQF3RSRRG72
kind: convention
title: Integration tests poll the ledger with read-only rusqlite on .jonggrang/state.db, not `jonggrang events`
about:
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: a11
  task: board-reexec-flake
  branch: master
created: 2026-12-25T15:17:56Z
---

Starting a 450 MB debug binary every 200 ms is slow under load. rusqlite is a jg-cli dev-dependency. Treat an open or query error as 0 (the table may not exist yet) and retry on the next poll. See events() in crates/jg-cli/tests/board_reexec.rs.

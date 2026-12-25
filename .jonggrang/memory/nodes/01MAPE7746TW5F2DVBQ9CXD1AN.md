---
id: 01MAPE7746TW5F2DVBQ9CXD1AN
kind: gotcha
title: Boards started from builds before v0.30.0 never re-exec; a stuck '(deleted)' board is usually one of those
about:
- crates/jg-cli/src/restale.rs
- docs/update.md
links: []
supersedes: []
by:
  agent: a11
  task: board-reexec-after-update
  branch: master
created: 2026-12-25T11:08:47Z
---

b8c96ca2 (self re-exec) first shipped in v0.30.0. On 2026-12-25 three boards from Dec 23 were still on deleted binaries and no board.reexec_start event existed. Rename-install fake swaps (tests/board_reexec.rs) re-exec fine. Restart such a board by hand once.

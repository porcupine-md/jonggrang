---
id: 01MAF7DWQH8BC048HKVQBX8QXC
kind: convention
title: 'TUI review state: Data.claims from the ledger (ids, not names); fixture t7 awaits review; UPDATE_SNAPSHOTS=1'
about:
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/snapshots/**
- crates/jg-cli/src/board.rs
links: []
supersedes: []
by:
  agent: a5
  task: ab-release
  branch: master
created: 2026-12-22T15:55:25Z
---

board::Snapshot carries no review claims, so Data.claims comes from p.ledger.review_claims() in gather(). Claims store agent ids: map them with shown(d, id). task_glyph has ◇ for Approval; the header counts every status; draw_strip shows "◇ awaiting review (checker, 2m)"; the detail panel shows commit + review. The fixture has t7 in approval claimed by `checker` (role reviewer); after changing the fixture run `UPDATE_SNAPSHOTS=1 cargo test -p jg-cli --bin jonggrang tui::` and read the 7 snapshots.

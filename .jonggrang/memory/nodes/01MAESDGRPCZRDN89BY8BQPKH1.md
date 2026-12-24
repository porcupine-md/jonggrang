---
id: 01MAESDGRPCZRDN89BY8BQPKH1
kind: convention
title: Snapshot tests
about:
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/snapshots/**
- crates/jg-view/src/snapshots/**
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

TUI rendering is pure and tested with ratatui TestBackend snapshots under src/snapshots/. Regenerate with UPDATE_SNAPSHOTS=1 cargo test -p <crate> and review the diff. The board must fit 60 columns. Clocks render in UTC under cfg(test) so snapshots don't depend on the time zone.

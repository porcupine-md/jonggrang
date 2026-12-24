---
id: 01MAJWQNFFV27XWH7DBXPN333W
kind: convention
title: Board Data lives in ui_loop; every ledger read in event_loop goes through reload(), never `?`
about:
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a12
  task: board-first-read-survives
  branch: master
created: 2026-12-24T02:05:28Z
---

tui::event_loop takes `data: &mut Data` owned by ui_loop (initialised to Data::empty(p)) so it survives re-entry after a failed re-exec. Use reload(note, ui, data, read(ui)): a failure keeps the last-known data, sets ui.read_error (shown in the header) and makes the loop retry every tick. A `?` on a read there closes the board's pane.

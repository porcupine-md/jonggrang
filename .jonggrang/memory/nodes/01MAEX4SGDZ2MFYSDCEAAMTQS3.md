---
id: 01MAEX4SGDZ2MFYSDCEAAMTQS3
kind: convention
title: jonggrang layout parks panes then move_pane in plan order
about:
- crates/jg-cli/src/relayout.rs
- crates/jg-cli/tests/relayout.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: layout-live
  branch: master
created: 2026-12-22T12:55:41Z
---

relayout::run_with loads the tab from jonggrang.yaml, matches agents to panes by ledger pane_id or pane label/title, and calls orchestrate::apply_tab_layout (new_tab park, then pane.move per layout::plan). The board pane is runtime.json board_pane or a pane labelled board. An empty preset prints the file's preset and does not touch candi. main.rs Layout (optional preset, --board, --save) dispatches run_with; that wiring lives in worker-1's main.rs lease.

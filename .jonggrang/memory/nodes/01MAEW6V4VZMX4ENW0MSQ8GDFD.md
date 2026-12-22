---
id: 01MAEW6V4VZMX4ENW0MSQ8GDFD
kind: convention
title: main-top plus board right is today's up layout
about:
- crates/jg-runtime/src/layout.rs
- crates/jg-runtime/src/lib.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: layout-presets
  branch: master
created: 2026-12-22T12:39:19Z
---

jg_runtime::layout::plan(MainTop, n, Right) is plan_layout(has_lead=true, workers=n-1): board split first (pane 0 keeps AGENTS_RATIO 0.64), then the lead keeps LEAD_RATIO 0.34, and the rest stack (one per row up to two, two per row from three). Grid is ceil(sqrt(n)) columns, not that 2-column tiling. move_pane sends pane.move destination type=tab with split right|down.

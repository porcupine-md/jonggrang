---
id: 01MAM044ZKNF5D3AM9CS6E7JNN
kind: module
title: 'Onboard harness picker: model.rs (Picker, Pick, open_picker, pick) + tui.rs (draw_picker, picker_key, picker_click)'
about:
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a12
  task: onboard-harness-picker
  branch: master
created: 2026-12-24T12:23:58Z
---

Onboard.picker is shared state; the up wizard reuses it through tui::picker_key/picker_click/draw_picker on w.team. Any new wizard over Onboard must route keys/clicks to the picker before its own text editing and clear picker in its go()/step change.

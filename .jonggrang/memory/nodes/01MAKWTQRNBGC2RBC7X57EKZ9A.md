---
id: 01MAKWTQRNBGC2RBC7X57EKZ9A
kind: gotcha
title: 'Onboard screen layout is tui::areas(o, area): 7 rows, the intro row''s height depends on the text'
about:
- crates/jg-cli/src/onboard/tui.rs
- crates/jg-cli/src/onboard/up.rs
links: []
supersedes: []
by:
  agent: a11
  task: onboard-ux-clarity
  branch: master
created: 2026-12-24T11:26:24Z
---

Rows: bar, header, intro (1-4 wrapped lines), body, hint, buttons (tui::BUTTONS = 5), keys. Clicks must hit-test with areas(o, area), not a fixed row. The up wizard has its own 5-row up::areas.

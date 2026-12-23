---
id: 01MAHK1JEMFBQCTY15V1TC0DGD
kind: convention
title: render_client_overlay takes the tab_badges flag; settings overlay rows for Indicators are 3 (INDICATOR_CHOICES)
about:
- candi/src/client/shell/settings.rs
- candi/src/client/shell/settings_overlay.rs
- candi/src/client/shell/overlays.rs
links: []
supersedes: []
by:
  agent: a12
  task: candi-tab-badges
  branch: master
created: 2026-12-23T13:56:53Z
---

Settings > Indicators: rows 0/1 are dots/symbols (saved as ui.status_indicators), row 2 (TAB_BADGES_CHOICE) toggles ui.tab_badges. A new Indicators row must bump INDICATOR_CHOICES in settings.rs. The overlay renderer gets client config values as extra parameters (see the tab_badges arg in overlays.rs, composition.rs, tests/graphics.rs).

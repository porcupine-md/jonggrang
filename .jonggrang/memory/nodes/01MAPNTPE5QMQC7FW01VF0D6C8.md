---
id: 01MAPNTPE5QMQC7FW01VF0D6C8
kind: fact
title: 'Header tab clicks: draw::header_tabs(rect) gives (mode, x0, x1) for both drawing and App::on_mouse'
about:
- crates/jg-view/src/draw.rs
- crates/jg-view/src/app.rs
links: []
supersedes: []
by:
  agent: a6
  task: viewer-tabs-hints
  branch: master
created: 2026-12-25T13:21:45Z
---

Tabs are ' K Label ' from VIEWS, starting at the header's x. on_mouse checks header_hit first, in every mode, and ignores the click while an input, help or a git modal is open. Change the header drawing and header_tabs together (a debug_assert compares their widths).

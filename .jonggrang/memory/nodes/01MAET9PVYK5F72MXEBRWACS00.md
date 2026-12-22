---
id: 01MAET9PVYK5F72MXEBRWACS00
kind: convention
title: 'Viewer scroll position is (scroll, skip): skip = wrapped rows of the top line hidden above the screen'
about:
- crates/jg-view/src/app.rs
- crates/jg-view/src/draw.rs
- crates/jg-view/src/text.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: view-wrap-scroll
  branch: master
created: 2026-12-22T12:05:56Z
---

With soft wrap on (not rendered markdown), App::scroll_by moves by screen rows and carries into `skip`. Set positions through scroll_to(line,row) / clamp_scroll / max_pos, and reset `skip` whenever you assign `scroll` directly. text::wrap_rows must stay in step with split_rows (draw), or scroll and drawing disagree on row counts.

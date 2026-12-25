---
id: 01MAPK2G43SA6W30WTGFH42RCH
kind: module
title: Diff review lives in jg-view/src/review.rs; surfaces enable it with DiffView::enable_review(task, ReviewSink)
about:
- crates/jg-view/src/diffview.rs
- crates/jg-view/src/review.rs
- crates/jg-view/src/app.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a6
  task: diff-review-to-lead
  branch: master
created: 2026-12-25T12:33:35Z
---

ReviewSink wraps a Fn(&str)->Result<String,String> (jg-cli: crate::link::review_sink(root) posts to the lead). Without enable_review (Git view preview) nothing changes. Surfaces must check dv.captures_keys() (not just jump.is_some()) before treating q/Esc as quit/back, and route mouse events to dv.on_mouse (it uses dv.body, set in draw).

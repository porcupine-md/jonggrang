---
id: 01MAPNTPE32GQW2BDEHWDS930Q
kind: convention
title: Viewer key hints and help come from binding tables in jg-view keys.rs; never write Hint lists by hand
about:
- crates/jg-view/src/keys.rs
- crates/jg-view/src/draw.rs
- crates/jg-view/src/gitdraw.rs
- crates/jg-view/src/diffview.rs
- crates/jg-view/src/review.rs
links: []
supersedes: []
by:
  agent: a6
  task: viewer-tabs-hints
  branch: master
created: 2026-12-25T13:21:45Z
---

Each screen has a &[Bind] table (draw.rs *_KEYS, diffview::KEYS/JUMP_KEYS, review::*_KEYS, gitdraw H_*). b() shows in the bar, h() is help only, r() needs review on. Order by usefulness with ? and q last: hint_bar drops from just before the ways out. A new key goes in the table, and keystests checks that every label names its letter keys.

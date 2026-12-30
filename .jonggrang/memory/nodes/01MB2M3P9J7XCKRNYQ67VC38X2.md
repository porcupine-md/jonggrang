---
id: 01MB2M3P9J7XCKRNYQ67VC38X2
kind: module
title: 'jg-view filesel.rs: the Files tab''s selection, copy, menu, Save as and open live in App.fsel'
about:
- crates/jg-view/src/filesel.rs
- crates/jg-view/src/app.rs
- crates/jg-view/src/draw.rs
links: []
supersedes: []
by:
  agent: a64
  task: files-copy-save
  branch: master
created: 2026-12-30T04:42:36Z
---

The selection is review::Selection over logical source lines (Show::Source only). It captures keys while sel or menu is open (App::fsel_captures; keys::active_table returns None then). Rows are painted in draw::viewer_rows through App::fsel_paint. The right-click menu uses review::menu_rect/menu_hit/draw_menu, which the diff menu shares too. Input::Save is the Save as line.

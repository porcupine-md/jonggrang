---
id: 01MAPJ7M52X0RQBY2ZWHHDN43G
kind: module
title: 'diffview.rs is the one diff renderer: DiffDoc → layout() rows → render_row(); DiffView embeds scroll/keys'
about:
- crates/jg-view/src/diffview.rs
- crates/jg-view/src/gitview.rs
- crates/jg-view/src/gitdraw.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a12
  task: diff-github-view
  branch: master
created: 2026-12-25T12:18:55Z
---

Every diff surface (files Changes/d, Git preview, board d, `jonggrang diff`) goes through crates/jg-view/src/diffview.rs. Rows are width-independent (Row::File/Hunk/Line/Pair...), so selection maps by row; split vs unified is decided in DiffView::prepare (or GitView::fit_preview) from the body width (SPLIT_MIN=100). Call prepare (prepare_page for full-screen pages) before drawing: it also lazily syntax-highlights the visible files.

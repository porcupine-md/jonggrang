---
id: 01MAR6A6AP9KN3X5JWBEKEF08T
kind: gotcha
title: jg-view theme::t() is terminal in jg-view's own tests but palette::active() elsewhere (jg-cli tests too)
about:
- crates/jg-view/src/theme.rs
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a2
  task: theme-viewer
  branch: feat/theme-palette
created: 2026-12-26T03:29:05Z
---

t() uses cfg!(test), so jg-view unit tests and snapshots never depend on the candi config. jg-cli builds jg-view without cfg(test), so jg_view::hints and diffview::draw_page in jg-cli tests read JONGGRANG_THEME / ~/.config/candi; set JONGGRANG_THEME=terminal (or palette::set_active) before asserting their colours. Snapshots are text-only, so colour changes never change them.

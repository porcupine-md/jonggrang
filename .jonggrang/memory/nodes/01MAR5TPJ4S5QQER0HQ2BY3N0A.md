---
id: 01MAR5TPJ4S5QQER0HQ2BY3N0A
kind: decision
title: 'Theme colours come only from candi: candi::theme exports tokens, jg_proto::palette maps them to roles'
about:
- crates/jg-proto/src/palette.rs
- candi/src/config/theme.rs
- crates/jg-cli/src/**
- crates/jg-view/src/**
links: []
supersedes: []
by:
  agent: a1
  task: theme-palette
  branch: feat/theme-palette
created: 2026-12-26T03:20:37Z
---

candi/src/config/theme.rs builds ThemeTokens from app::state::Palette (re-exported as candi::theme in lib.rs). jg_proto::palette::Palette::from_tokens turns them into roles (base=surface_dim, mantle=panel_bg, crust derived, status hues ok/info/warn/error/review, diff bgs mixed from base). Never add a hex table in jonggrang. Screens use palette::active() (JONGGRANG_THEME, else candi config, once per process).

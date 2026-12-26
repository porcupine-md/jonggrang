---
id: 01MAR7EFVZA15BGYRMYHK6MX45
kind: gotcha
title: 'rose-pine: board border/faint colour equals panel_bg, so rules, troughs and the detail title vanish'
about:
- crates/jg-proto/src/palette.rs
- crates/jg-cli/src/tui/**
- crates/jg-view/src/**
links: []
supersedes: []
by:
  agent: a3
  task: theme-shots
  branch: feat/theme-palette
created: 2026-12-26T03:48:54Z
---

Seen in theme-shots: the board draws borders in rgb(38,35,58) on a rgb(38,35,58) panel. Also terminal theme Changes tab: selected commit id is cyan on the cyan selection bar.

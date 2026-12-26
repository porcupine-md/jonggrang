---
id: 01MAR5TPJ6NSNFCZ6Z32Y3TXA6
kind: gotcha
title: Some candi themes fail WCAG and repeat hues; Palette fixes text contrast and status-hue clashes
about:
- crates/jg-proto/src/palette.rs
links: []
supersedes: []
by:
  agent: a1
  task: theme-palette
  branch: feat/theme-palette
created: 2026-12-26T03:20:37Z
---

solarized-light and tokyo-night-day ship text below 4.5:1, so from_tokens moves text toward black or white. In vesper, mauve is almost equal to peach, so review falls back to teal (MIN_STATUS_DISTANCE 70, redmean). Tests in palette.rs enforce both for every built-in theme.

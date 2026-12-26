---
id: 01MAR6A6AQ5Q1PJQ9W4G6HZS4Y
kind: decision
title: Viewer syntax theme follows the palette; token colours nudged to 3:1 contrast on base
about:
- crates/jg-view/src/highlight.rs
- docs/themes.md
links: []
supersedes: []
by:
  agent: a2
  task: theme-viewer
  branch: feat/theme-palette
created: 2026-12-26T03:29:05Z
---

highlight::theme_name: terminal -> base16-ocean.dark, solarized* -> Solarized (dark/light), other dark -> base16-eighties.dark, light -> InspiredGitHub (all bundled in syntect default-themes). highlight::legible mixes a token fg towards palette text until 3:1 on base; no-op for the terminal theme (Reset base).

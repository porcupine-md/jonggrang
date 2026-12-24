---
id: 01MAK35JTEC82CNGPC4PCTDE4G
kind: gotcha
title: candi config path/themes are mirrored in onboard/candi_cfg.rs
about:
- crates/jg-cli/src/onboard/candi_cfg.rs
- candi/src/config/io.rs
- candi/src/config/theme.rs
links: []
supersedes: []
by:
  agent: a12
  task: onboard-tui
  branch: master
created: 2026-12-24T03:57:56Z
---

candi::config is private: $CANDI_CONFIG_PATH, else $XDG_CONFIG_HOME or ~/.config + candi (candi-dev in debug builds) /config.toml; THEMES copies candi THEME_NAMES. Change both together.

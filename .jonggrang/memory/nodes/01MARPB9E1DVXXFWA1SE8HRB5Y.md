---
id: 01MARPB9E1DVXXFWA1SE8HRB5Y
kind: fact
title: candi copy mode inner keys are hardcoded; only the entry action `copy_mode` (prefix+[) is configurable
about:
- candi/src/client/shell/copy_mode.rs
- candi/src/server/pane_input.rs
- docs/keybindings.md
links: []
supersedes: []
by:
  agent: a31
  task: copy-mode-docs
  branch: master
created: 2026-12-26T08:09:18Z
---

Key dispatch is route_copy_mode_key in candi/src/client/shell/copy_mode.rs. Plain PgUp/PgDn scroll host scrollback only when the pane has no alternate screen and no mouse reporting (server/pane_input.rs, pane/terminal.rs plain_page_keys_use_host_scrollback). Keep docs/keybindings.md 'Scrolling and copy mode' in sync when changing them.

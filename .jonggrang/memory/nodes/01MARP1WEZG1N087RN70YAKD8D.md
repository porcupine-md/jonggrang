---
id: 01MARP1WEZG1N087RN70YAKD8D
kind: gotcha
title: Key config is read only when main calls keys::set_config_path; tests get defaults or keys::set_thread_keymaps
about:
- crates/jg-view/src/keys.rs
- crates/jg-cli/src/main.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a30
  task: board-viewer-keys
  branch: master
created: 2026-12-26T08:04:10Z
---

Unit tests in jg-view and jg-cli never read the user's candi config. To test a rebind, call jg_view::keys::set_thread_keymaps(board, viewer) (thread-local) and reset it to the defaults afterwards.

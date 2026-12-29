---
id: 01MB09PWEKM2HYK8968QA6DPJM
kind: decision
title: Outer-terminal graphics are decided per client in the client process; the server is unaware
about:
- candi/src/graphics_detect.rs
- candi/src/client/**
- candi/src/kitty_graphics*
links: []
supersedes: []
by:
  agent: a58
  task: candi-gfx-detect
  branch: master
created: 2026-12-29T07:02:22Z
---

candi/src/graphics_detect.rs decide() runs in client/mod.rs after setup_terminal; it sets loop_config.kitty_graphics_enabled, which ClientState checks before every graphics write. Server-side kitty_graphics::is_enabled() only means the config is not false (pane terminals accept kitty graphics, and panes get CANDI_IMAGE_PROTOCOL / PI_IMAGE_PROTOCOL). iterm2/sixel are reported, not translated.

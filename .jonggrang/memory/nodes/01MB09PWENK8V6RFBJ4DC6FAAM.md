---
id: 01MB09PWENK8V6RFBJ4DC6FAAM
kind: fact
title: Pi reads image support only from env; PI_IMAGE_PROTOCOL=kitty|iterm2|none overrides it
about:
- candi/src/pane.rs
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: a58
  task: candi-gfx-detect
  branch: master
created: 2026-12-29T07:02:22Z
---

pi-tui detectCapabilities checks TMUX first, then TERM_PROGRAM (knows herdr, kitty, ghostty, wezterm and others, not candi), then the PI_IMAGE_PROTOCOL override. setCapabilityOverrides exists but is not wired to the extension API. candi sets PI_IMAGE_PROTOCOL=kitty in panes unless the user already set it.

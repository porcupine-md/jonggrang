---
id: 01MAK6F4P6PB5S2N68TJA9V0YM
kind: decision
title: 'Default tab keys: alt+left/right (no prefix) besides prefix+p/n; ctrl+left/right are never bound'
about:
- candi/src/config/**
- candi/src/lib.rs
- docs/keybindings.md
links: []
supersedes: []
by:
  agent: a12
  task: tab-ctrl-arrows
  branch: master
created: 2026-12-24T04:55:35Z
---

Owner decision: ctrl+arrows stay word-jump for the pane. alt/option+arrows switch tabs. Don't add ctrl+left/right defaults.

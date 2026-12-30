---
id: 01MB2M3P9K454NP9CB2ZGX5ADZ
kind: gotcha
title: 'jg-view: adding a bar binding to VIEW_KEYS changes the code_* snapshots'' hint bar'
about:
- crates/jg-view/src/draw.rs
- crates/jg-view/src/keys.rs
- crates/jg-view/src/keystests.rs
links: []
supersedes: []
by:
  agent: a64
  task: files-copy-save
  branch: master
created: 2026-12-30T04:42:36Z
---

The bar shortens labels or drops later bindings to fit. Put new bar bindings late (before HELP/QUIT) so narrow bars drop them first, then check the snapshots with UPDATE_SNAPSHOTS=1 and git diff. A new key table needs an entry in keys::tables(), plus FIXED in keystests.rs if its keys cannot be rebound, and every new action must be named in docs/keybindings.md (docs_list_every_action).

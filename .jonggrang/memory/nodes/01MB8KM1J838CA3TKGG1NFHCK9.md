---
id: 01MB8KM1J838CA3TKGG1NFHCK9
kind: convention
title: Pane-scan prompt detection for working agents must use screen_prompt (strict), never screen_options
about:
- crates/jg-cli/src/board/panescan.rs
- crates/jg-hook/src/harness/state.rs
links: []
supersedes: []
by:
  agent: a102
  task: needs-input-stacked-prompts-2
  branch: master
created: 2027-01-01T12:29:30Z
---

screen_options matches any numbered list in agent output. screen_prompt requires a menu from 1. with a ❯/›/> cursor, a '?' question within 2 lines above, and the menu last on the pane (≤2 key-hint lines below). panescan::tick_with takes now and quiet for tests; production uses HOOK_FRESH_SECS=20 and STALL_SCAN_SECS=10.

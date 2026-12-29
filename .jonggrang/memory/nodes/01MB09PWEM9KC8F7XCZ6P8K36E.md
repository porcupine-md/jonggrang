---
id: 01MB09PWEM9KC8F7XCZ6P8K36E
kind: gotcha
title: The startup probe must drop only the kitty reply with i=31 from buffered input; other APC strings stay input
about:
- candi/src/client/terminal_setup.rs
links: []
supersedes: []
by:
  agent: a58
  task: candi-gfx-detect
  branch: master
created: 2026-12-29T07:02:22Z
---

consume_host_keyboard_probe_responses skips control strings; the graphics reply is drained only when GraphicsProbe::record_apc matches our query id (KITTY_QUERY_ID=31). DA1 must stay last in host_capability_query: its reply ends the wait, and a missing kitty reply before it means no kitty.

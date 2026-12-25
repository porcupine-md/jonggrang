---
id: 01MAP26VXFBHJGMDAZETS0T3G0
kind: fact
title: Claude transcripts repeat usage per content block; recent versions write no cost
about:
- crates/jg-hook/src/usage.rs
- crates/jg-hook/src/identity.rs
links: []
supersedes: []
by:
  agent: a12
  task: cost-summary
  branch: master
created: 2026-12-25T07:38:53Z
---

Each content block of one API message is its own line with the same message.id and the same usage. Count each id once; repeats are consecutive. Recent Claude Code writes no `cost-state` (totalCostUSD) lines, so cost is unknown. Pi assistant messages carry usage {input, output, cacheRead, cacheWrite, cost.total}.

---
id: 01MB5SENQSG83WMKTF4M3STN54
kind: gotcha
title: Watchdog restarts a no-task agent that handed off or sits at the limit; fresh_at meta rate-limits it
about:
- crates/jg-cli/src/watchdog.rs
- crates/jg-cli/src/watchdog/**
links: []
supersedes: []
by:
  agent: a87
  task: handoff-reclaim-guard
  branch: master
created: 2026-12-31T10:13:42Z
---

watchdog::fresh_due/restart_fresh run in the no-task branch of round (they replaced plain "recovered: no task in hand" in those cases). watchdog.fresh_at.<id> stops a repeat restart within stuck_minutes/2, because a fake or failed restart leaves context_used high. Leads are never restarted for context. An agent in a waiting task is also left alone.

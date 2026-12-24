---
id: 01MAGKVQR471F49C3H1QS8R1SB
kind: decision
title: Compact mode tracks its hidden agents with compact.hid.<id> marks that unhide_agent clears
about:
- crates/jg-cli/src/compact.rs
- crates/jg-cli/src/agentcmd.rs
- crates/jg-core/src/lib.rs
links: []
supersedes: []
by:
  agent: a11
  task: compact-cli
  branch: master
created: 2026-12-23T04:51:56Z
---

Ledger::unhide_agent also takes compact.hid.<id>, so any path that shows or stops an agent (agent show, stop, relaunch) removes it from what `compact off` will show. A hand re-hide afterwards does not re-add the mark. Code that hides on compact's behalf must call mark_compact_hidden; compact::hide_new does this for agent add and relaunch.

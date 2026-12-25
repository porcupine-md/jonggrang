---
id: 01MAQ0JMFKK132ZEH9KN58GGB7
kind: module
title: 'watchdog.rs: stuck-agent detection and recovery, state in meta watchdog.stuck.<agent-id>'
about:
- crates/jg-cli/src/watchdog.rs
- crates/jg-cli/src/watchdog/**
- crates/jg-cli/src/engine.rs
- crates/jg-cli/src/board.rs
links: []
supersedes: []
by:
  agent: a12
  task: agent-watchdog
  branch: master
created: 2026-12-25T16:29:36Z
---

Engine::tick calls watchdog::tick every round, also without candi. Pure parts: Track::observe/failed/progressed and detect(), unit-tested with synthetic samples. Recovery steps go Nudged, then HandoffAsked, then LeadTold, one step per stuck_minutes/2. Restarts use restale::installed_restarter (agent stop + agent restart). The board reads stuck reasons with watchdog::stuck_reasons into Snapshot.stuck.

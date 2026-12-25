---
id: 01MAQ0JKKX8B8Q4B3VXCB0R6E5
kind: decision
title: CI reactions keep all state in ci.* ledger events, and gh runs off the board thread
about:
- crates/jg-cli/src/ci.rs
- crates/jg-cli/src/ci/**
- crates/jg-cli/src/engine.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a11
  task: ci-react
  branch: master
created: 2026-12-25T16:29:35Z
---

ci.watch, ci.run, ci.failed, ci.settled, ci.fix, ci.limit and ci.pr are the only state. The limit counts ci.fix events since the last successful ci.run of that workflow on the branch. ci::tick spawns at most one poll thread every 30s and returns log lines. The header badge goes through a static (ci::header_badge) because the TUI draws on another thread.

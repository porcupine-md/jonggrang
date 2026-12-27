---
id: 01MAW1NENZ9FEBS1ZG5CY50P61
kind: decision
title: Claude trust is pre-accepted in ~/.claude.json via a text splice (claudetrust.rs), not serde re-serialisation
about:
- crates/jg-cli/src/claudetrust.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a47
  task: claude-trust
  branch: master
created: 2026-12-27T15:24:49Z
---

The workspace's serde_json lacks preserve_order, and enabling it would change Map order across all crates. claudetrust splices only the one member, re-parses to verify, then writes atomically (temp + rename, mode kept, symlink target written). It runs from agent_launch_in for kind claude && yolo, skipped under cfg(test).

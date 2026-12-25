---
id: 01MAP3XZZDXQYN1W4WMR8RRATA
kind: decision
title: A nudge holds its task for the nudged agent for 120 s (engine.rs NUDGE_HOLD_SECS, held_for_other)
about:
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a13
  task: nudge-lease-aware
  branch: master
created: 2026-12-25T08:08:59Z
---

The nudged agent's pane turns 'working' as it reads the prompt, so the next round saw the task still queued and offered it to another idle agent. The hold is rebuilt from agent.nudged events (Engine.offers), so several boards agree. It ends early when that agent is gone or has another task.

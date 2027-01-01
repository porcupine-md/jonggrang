---
id: 01MB8SSBM5QZ739RMTB8JQYG2W
kind: decision
title: Interrupted turns go idle via the transcript marker, checked by the board each round (board/interrupt.rs)
about:
- crates/jg-cli/src/board/**
- crates/jg-core/src/agentstate.rs
links: []
supersedes: []
by:
  agent: a114
  task: interrupt-state-idle
  branch: master
created: 2027-01-01T14:17:16Z
---

Claude Code fires no Stop hook on esc. board::interrupt::tick (called from panescan::tick) reads the last 64 KiB of the agent's transcript when its size changed; the newest user/assistant entry being the marker → SqliteLedger::set_interrupted(agent, marker_unix_secs) → idle, detail.text "interrupted". set_interrupted ignores a marker older than the latest hook activity (tx_hook_at) to avoid false idle after a new prompt.

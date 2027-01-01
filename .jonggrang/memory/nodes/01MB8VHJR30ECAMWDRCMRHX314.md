---
id: 01MB8VHJR30ECAMWDRCMRHX314
kind: decision
title: A tool call in flight keeps an agent `working`; only Stop, the interrupt marker, a real prompt or the 30 min cap end it
about:
- crates/jg-core/src/agentstate.rs
- crates/jg-cli/src/board/panescan.rs
links: []
supersedes: []
by:
  agent: a114
  task: state-working-inflight-tool
  branch: master
created: 2027-01-01T14:47:58Z
---

agent_call rows are the calls in flight (PreToolUse without PostToolUse). tx_in_flight = calls exist and hook activity within IN_FLIGHT_MAX_SECS (1800). set_screen_dialog refuses a dialog over a running call; the pane scan's set_quiet_idle(now - cap) is the only quiet-time path to idle and needs candi live != working and no prompt on screen.

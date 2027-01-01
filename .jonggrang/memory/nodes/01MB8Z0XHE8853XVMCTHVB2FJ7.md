---
id: 01MB8Z0XHE8853XVMCTHVB2FJ7
kind: decision
title: Nudge dedupe is per agent by the set of claimable (task, rev) pairs
about:
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a115
  task: nudge-lease-waiting
  branch: master
created: 2027-01-01T15:48:46Z
---

agent.nudged events carry data.ready = [[id, rev], ...]; an agent is nudged again only when that set changes. Tasks offered to another agent in the same round, or held by a recent nudge, count as leased for overlap, so two agents are not nudged toward tasks where one claim blocks the other.

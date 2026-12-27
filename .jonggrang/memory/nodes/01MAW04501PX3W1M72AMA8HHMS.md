---
id: 01MAW04501PX3W1M72AMA8HHMS
kind: convention
title: 'Operator confirm: static tools in needs_confirm, candi targets in candi_confirm, both via Operator::confirm'
about:
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a48
  task: operator-candi
  branch: master
created: 2026-12-27T14:57:53Z
---

candi tools resolve their target first, then call op.confirm(tool, candi_confirm(tool, Target)). Part 3's candi prompt should replace the refusal in Operator::confirm / confirm_refusal only.

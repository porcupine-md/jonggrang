---
id: 01MAW1KP0N1YNBSCNWC46E5XSC
kind: gotcha
title: Operator confirm happens inside the tool after resolve(), not in gate()
about:
- crates/jg-mcp/src/operator*.rs
- crates/jg-mcp/src/tests_operator*.rs
links: []
supersedes: []
by:
  agent: a48
  task: operator-confirm
  branch: master
created: 2026-12-27T15:23:51Z
---

gate() only does the read-only refusal now. team_down/session_move call op.confirm(name, confirm_reason(..)) after resolve() and candi tools call op.confirm(name, candi_confirm(..)), so op.touched is set and refusals are logged in the project event log with outcome denied/timed_out/no_confirmer. Tests inject answers with Operator::with_confirmer(&|a: &Ask| Verdict::..); without a confirmer every confirm is Verdict::Nobody. Supersedes the 'part 3 should swap the refusal in gate()' advice.

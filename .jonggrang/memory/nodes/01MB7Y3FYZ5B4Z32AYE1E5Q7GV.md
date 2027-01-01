---
id: 01MB7Y3FYZ5B4Z32AYE1E5Q7GV
kind: gotcha
title: Hook keeps per-agent context state in .jonggrang/context/<agent-id>.json; tests need a local jonggrang.yaml
about:
- crates/jg-hook/src/identity.rs
- crates/jg-cli/src/board.rs
links: []
supersedes: []
by:
  agent: a105
  task: context-window-from-model
  branch: master
created: 2027-01-01T06:13:28Z
---

State: tokens, peak, model, reported. The peak makes a stepped-up 1M window sticky after compaction; it resets when the model changes. Tests calling explicit_budget/context_report on a temp root must write a jonggrang.yaml there, or the user's global ~/.config/jonggrang/jonggrang.yaml is read.

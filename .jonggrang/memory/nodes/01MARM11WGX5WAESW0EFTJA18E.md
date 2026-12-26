---
id: 01MARM11WGX5WAESW0EFTJA18E
kind: decision
title: A failed gate's output is a summary; the full output is in .jonggrang/gates/<task>-<n>.log
about:
- crates/jg-core/src/gate.rs
- crates/jg-core/src/gate/**
- crates/jg-mcp/src/lib.rs
- crates/jg-cli/src/task.rs
links: []
supersedes: []
by:
  agent: a31
  task: gate-output-summary
  branch: master
created: 2026-12-26T07:28:45Z
---

gate::run_task_gate (shared run in finish_with, isolated run in run_isolated) saves the full output on failure and puts summary::summarize's text (about 150 lines, log path included) in GateResult.output, which is also the review note. run_gate / run_gate_env still return the raw 4 KiB tail. To recognise a new tool, add a branch in summary.rs recognise() and a fixture in gate/fixtures/.

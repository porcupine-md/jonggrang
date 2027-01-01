---
id: 01MB8T93PGMX72GM877REAT8A3
kind: decision
title: Gate output tail is kept in ledger meta `gate_output:<task>`; gate_log prefers the log file, then the ledger
about:
- crates/jg-core/src/gate.rs
- crates/jg-core/src/gate/**
- crates/jg-core/src/lib.rs
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a115
  task: events-gaps
  branch: master
created: 2027-01-01T14:25:52Z
---

run_task_gate notes a 64 KiB tail (gate::output::note, thread-local) on every run; finish_opts takes the note of the deciding run and writes it in the phase-4 transaction. SqliteLedger::last_gate_output(task) reads it. A new gate path must call run_task_gate (or output::note) on the finishing thread, or the ledger copy goes stale.

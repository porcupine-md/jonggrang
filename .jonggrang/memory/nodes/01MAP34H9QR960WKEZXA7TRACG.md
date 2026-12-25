---
id: 01MAP34H9QR960WKEZXA7TRACG
kind: fact
title: Session summary state lives in ledger meta summary.key/path/headline/dismissed; reports in .jonggrang/reports/
about:
- crates/jg-cli/src/automate.rs
- crates/jg-cli/src/board.rs
links: []
supersedes: []
by:
  agent: a12
  task: session-summary
  branch: master
created: 2026-12-25T07:55:05Z
---

automate::summary_tick claims a drained board by CAS on summary.key (tasks:last-updated, same key as all_done automations). board::open_summary / dismiss_summary read and hide it. The lead also gets a board update, so tests that read the lead's inbox after all tasks are done see an extra message.

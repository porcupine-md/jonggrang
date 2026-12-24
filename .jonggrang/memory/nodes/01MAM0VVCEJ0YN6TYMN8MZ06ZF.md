---
id: 01MAM0VVCEJ0YN6TYMN8MZ06ZF
kind: fact
title: 'Stress result for candi-timing-flakes: 0/30 failures for each test under load'
about:
- candi/src/persist/restore.rs
- candi/src/plugin_installations.rs
links: []
supersedes: []
by:
  agent: a13
  task: candi-timing-flakes
  branch: master
created: 2026-12-24T12:36:54Z
---

After the fix: live_handoff_resumes_background_and_hidden_tab_pane_readers and plugin_installations::tests (3 tests) each ran 30 times while two full `cargo test --lib` loops ran in parallel (load avg ~6-7): 0 failures. Before the fix neither reproduced locally; the causes were found by reading the code.

---
id: 01MAHFMYXGF4PND7HXGGB8YP4H
kind: convention
title: Each available harness needs an e2e_tests! line in crates/jg-cli/tests/e2e_harness.rs
about:
- crates/jg-cli/tests/e2e_harness*.rs
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a11
  task: harness-docs-e2e-2
  branch: master
created: 2026-12-23T12:57:34Z
---

every_available_harness_has_an_e2e_test fails when harness::KINDS gains a kind without a line. The e2e derives expected argv/env from harness::launch_in and model_launch, so adapter changes don't need test edits.

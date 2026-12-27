---
id: 01MATEG5X5JYV0DQCE7EBGBK4C
kind: convention
title: Tests that run a file they wrote must use write_executable/copy_executable (candi::test_support, jg_core::testexec)
about:
- candi/src/**
- crates/**/tests.rs
- crates/**/tests/**
- crates/jg-cli/src/**
- crates/jg-mcp/src/tests_*.rs
links: []
supersedes:
- 01MARM0E7VFQAPSWMH3DMQBBHH
by:
  agent: a41
  task: etxtbsy-deflake
  branch: master
created: 2026-12-27T00:30:39Z
---

Writing an executable in the test process (fs::write/fs::copy + set_permissions) and then exec'ing it fails at random with ETXTBSY ('Text file busy', os error 26): a fork from a sibling test thread inherits the write fd until it execs. The helpers write from a sh child (cat > tmp && chmod 755 && mv), so no fd ever lives in the test process. In candi use crate::test_support::{write_executable, copy_executable} (cfg(test)); in jg-core/jg-mcp/jg-cli (unit and tests/) use jg_core::testexec::{...}. This also covers files that git hooks or child processes exec.

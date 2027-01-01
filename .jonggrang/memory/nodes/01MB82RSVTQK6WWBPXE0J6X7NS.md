---
id: 01MB82RSVTQK6WWBPXE0J6X7NS
kind: convention
title: candi integration tests (candi/tests/**) install scripts with support::write_executable(dst, body, mode)
about:
- candi/tests/**
links: []
supersedes: []
by:
  agent: a102
  task: flaky-etxtbsy-crates
  branch: master
created: 2027-01-01T07:35:00Z
---

candi/tests/support/exec.rs holds the sh-child helper. Files that include `pub mod support` call support::write_executable (cli tests: crate::support::write_executable). Files without support (remote_attach, machine_setup, machine_api) pull it in with #[path = "support/exec.rs"] mod exec. The lib's crate::test_support is cfg(test) and unreachable from tests/.

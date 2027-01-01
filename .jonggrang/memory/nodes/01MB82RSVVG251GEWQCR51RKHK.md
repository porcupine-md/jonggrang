---
id: 01MB82RSVVG251GEWQCR51RKHK
kind: decision
title: Product code that must exec a freshly written file uses jg_core::testexec::try_write_executable
about:
- crates/jg-core/src/testexec.rs
- crates/jg-cli/src/e2e/sandbox.rs
- crates/jg-tunnel/**
- crates/jonggrang-sdk/tests/**
- sdk/esp32-iroh/tests/**
links: []
supersedes:
- 01MB81MBFA2GTZ95B1YH5KJHSE
by:
  agent: a102
  task: flaky-etxtbsy-crates
  branch: master
created: 2027-01-01T07:35:00Z
---

It returns io::Result instead of panicking; write_executable/copy_executable wrap it. e2e sandbox install_bin uses it. jg-tunnel and jonggrang-sdk have jg-core as a dev-dep for testexec. esp32-iroh (its own workspace) keeps a local copy in tests/host.rs.

---
id: 01MB81MBFA2GTZ95B1YH5KJHSE
kind: fact
title: ETXTBSY write-then-exec test sites still left outside jg-cli (no jg-core dep)
about:
- crates/jg-tunnel/**
- crates/jonggrang-sdk/**
- crates/jg-hook/tests/**
- sdk/esp32-iroh/tests/**
- candi/tests/**
- crates/jg-cli/src/e2e/sandbox.rs
links: []
supersedes: []
by:
  agent: a106
  task: flaky-etxtbsy-rest
  branch: master
created: 2027-01-01T07:15:06Z
---

Not fixed by flaky-etxtbsy-rest: jg-tunnel src/daemon/tests.rs:536,618,882 and src/lite/tests.rs:32,470; jonggrang-sdk tests/common/mod.rs:200, tests/daemon.rs:96; jg-hook tests/redteam.rs:219; sdk/esp32-iroh tests/host.rs:60; candi tests (live_handoff.rs, api_ping.rs, cli/agents.rs, remote_attach.rs, machine_*.rs, client_mode.rs, integration/tests.rs:347, client/shell/local_mcp/tests.rs:62). Fix: add jg-core as a dev-dependency (or copy the sh+rename helper; candi is a separate workspace) and use testexec::write_executable. jg-cli src/e2e/sandbox.rs install_bin (product code) has the same pattern. update/tests.rs already retries.

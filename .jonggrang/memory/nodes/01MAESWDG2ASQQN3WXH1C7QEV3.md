---
id: 01MAESWDG2ASQQN3WXH1C7QEV3
kind: convention
title: 'Binary e2e with the engine: run `jonggrang watch --json` as a child against an in-test fake candi socket'
about:
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: worker-1
  task: barrier-test
  branch: master
created: 2026-12-22T11:58:41Z
---

fakecandi.rs is cfg(test) inside the bin, so tests/ can't use it; tests/barrier.rs has its own small socket fake (CANDI_SOCKET_PATH env) answering agent.get idle+interactive_ready and recording agent.prompt. `watch` exits 0 once all tasks are done, which makes a clean end-of-run barrier. Poll ledger state (eventually()) instead of sleeping.

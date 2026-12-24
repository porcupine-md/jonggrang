---
id: 01MAKZT1AKP4T9000TB786BM7Y
kind: convention
title: 'candi headless tests: build temp dirs with unique_test_dir(prefix), not pid+nanos'
about:
- candi/src/server/headless/tests/**
- candi/src/server/**
links: []
supersedes: []
by:
  agent: a11
  task: candi-test-socket-flake
  branch: master
created: 2026-12-24T12:18:26Z
---

server/headless/tests/mod.rs::unique_test_dir adds a process-wide counter. pid+SystemTime nanos alone collided between parallel tests (AddrInUse on client.sock in CI).

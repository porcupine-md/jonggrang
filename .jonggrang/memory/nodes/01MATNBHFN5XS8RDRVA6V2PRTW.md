---
id: 01MATNBHFN5XS8RDRVA6V2PRTW
kind: gotcha
title: Tests that write then exec a fake script can hit ETXTBSY under parallel test threads
about:
- candi/src/**
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-menu
  branch: master
created: 2026-12-27T02:30:27Z
---

Another thread's fork inherits the open write fd briefly; exec then fails with os error 26 (Text file busy). local_mcp::spawn retries on raw_os_error 26; do the same for any spawn of a freshly written binary.

---
id: 01MB9RHQSD8CPBPPE0ZCT2VD8D
kind: convention
title: 'data.code is derived from error text: add a pattern to error_code/host_code rather than change texts'
about:
- crates/jg-mcp/src/operator.rs
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a118
  task: op-names-pending-codes
  branch: master
created: 2027-01-01T23:14:52Z
---

operator.rs error_code maps texts to fine codes, and host_code maps those to data.code (failed -> internal). A new user-explainable error should match an existing pattern (prefix 'not running:', 'unsupported:', 'no ', 'must be', 'pass ', ...) or get a new pattern plus a row in tests_operator.rs host_codes_cover_every_code_class. The missing-workspace case reuses not_running on purpose (no new enum value).

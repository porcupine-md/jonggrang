---
id: 01MB9SAKXZZQP890EPHS842ZF8
kind: convention
title: '`jonggrang mcp --operator` startup failures: StartupError -> JSON stderr line + exit 80-88'
about:
- crates/jg-cli/src/mcp_startup.rs
- crates/jg-cli/src/main.rs
- crates/jg-mcp/src/operator_startup.rs
- crates/jonggrang-sdk/src/error.rs
links: []
supersedes: []
by:
  agent: a118
  task: operator-startup-reason
  branch: master
created: 2027-01-01T23:28:27Z
---

Any failure before the operator serves must be a jg_mcp::operator_startup::StartupError returned from operator_serve in main.rs (report() prints human line, hint, then the {"jonggrang_error":{code,message,hint}} line and returns the exit status). New codes go in StartupCode::ALL with a new exit status, the SDK's STARTUP_CODES, and the table in docs/operator-mcp.md#startup-failures. Clap errors for mcp --operator go through mcp_startup::clap_error before json_usage_error.

---
id: 01MAV4PYAG83A20EM9WVK7K4X6
kind: convention
title: LOCAL_MCP_FILE in jg-hook must match jg-cli localmcp::store::FILE
about:
- crates/jg-cli/src/localmcp/store.rs
- crates/jg-hook/src/protected.rs
links: []
supersedes: []
by:
  agent: a45
  task: guard-local-mcp-store
  branch: master
created: 2026-12-27T06:58:49Z
---

jg-hook cannot depend on jg-cli, so protected::LOCAL_MCP_FILE duplicates the registry file name; renaming the registry or adding an override env in store.rs must update protected.rs too.

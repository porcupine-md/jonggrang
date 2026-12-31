---
id: 01MB6AGK78M18AG3RSYMWZCC74
kind: convention
title: Read-only operator tools never return device ids or names (host_info, tunnel_devices, tunnel_status connections)
about:
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a96
  task: api-rule-coverage-2
  branch: master
created: 2026-12-31T15:11:51Z
---

tunnel_devices is control/full only; tunnel_status strips device and name from connections in read-only mode. Any new tool that passes through tunnel/daemon documents must do the same.

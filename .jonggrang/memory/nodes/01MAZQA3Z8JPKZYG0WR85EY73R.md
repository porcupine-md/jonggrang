---
id: 01MAZQA3Z8JPKZYG0WR85EY73R
kind: decision
title: Operator stream = child `jonggrang mcp --operator` per stream; device in env JG_TUNNEL_DEVICE
about:
- crates/jg-tunnel/src/daemon.rs
- crates/jg-mcp/src/operator.rs
links: []
supersedes: []
by:
  agent: a56
  task: sdk-protocol
  branch: master
created: 2026-12-29T01:40:49Z
---

jg-tunnel does not depend on jg-mcp. The daemon passes --mode (the device's current mode) and --project (DaemonConfig.operator_projects). OperatorConfig::resolve reads JG_TUNNEL_DEVICE into cfg.device, which is logged as `device` and named in confirm prompts.

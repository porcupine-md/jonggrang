---
id: 01MATWSJ1A3SQKSWHJWRBPZ7M6
kind: gotcha
title: mcp-proxy emits notifications/tools/list_changed lines; tests counting its output must filter notifications
about:
- crates/jg-cli/src/localmcp/proxy.rs
- e2e/35-local-mcp.yaml
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-offline-tools
  branch: master
created: 2026-12-27T04:40:26Z
---

It sends one after connecting when it had answered offline, and Proxy::watch (started in run, not Proxy::new) sends one per registration change for its name. Unit tests call p.watch(short) explicitly when they need it.

---
id: 01MATV733J3HP63EQCD6H2CE6H
kind: convention
title: Each attach keeps all local MCP state in one dir under the runtime dir, with an `owner` JSON file
about:
- crates/jg-cli/src/remote/localmcp.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-signal-cleanup
  branch: master
created: 2026-12-27T04:12:52Z
---

<runtime>/<hex>/ holds ctl socket c, bridge dir, confirm-<hex> dir and owner {pid,start,target}. sweep_stale only removes dirs that have an owner file whose process is gone; dirs without one (the host side's registration dirs when attaching from the host itself) are never touched.

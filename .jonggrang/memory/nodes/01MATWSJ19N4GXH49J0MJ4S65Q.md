---
id: 01MATWSJ19N4GXH49J0MJ4S65Q
kind: decision
title: 'mcp-forward register stdin: line 1 token, optional line 2 JSON {name:[tools]} cached as State.listed'
about:
- crates/jg-cli/src/localmcp/**
- crates/jg-cli/src/remote/**
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-offline-tools
  branch: master
created: 2026-12-27T04:40:26Z
---

Attach asks tools/list through its own bridge (bridge::list_tools, ids jg-init/jg-tools) and sends wire::cacheable_tools output; register_with re-cuts it by the allowlist and keeps an earlier list for names that sent none. Change.changed is now names-only: allowlist/confirm/tool-list changes reach agents via mcp-proxy's tools/list_changed, not restarts.

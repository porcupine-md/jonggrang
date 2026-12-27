---
id: 01MATKRJ31QWKH01HGC1T8M7Q0
kind: decision
title: 'Local MCP server state: runtime_dir()/sessions/<session>.json + <rand>/{token,s}; unregister keeps names'
about:
- crates/jg-cli/src/localmcp/**
- crates/jg-cli/src/remote.rs
- crates/jg-cli/src/restale.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-bridge
  branch: master
created: 2026-12-27T02:02:36Z
---

localmcp::wire::runtime_dir() ($JG_LOCAL_MCP_DIR, else $XDG_RUNTIME_DIR/jonggrang/mcp, else ~/.local/state/jonggrang/mcp) holds sessions/<session>.json (0600: names, tools, dir; never the token) and per-registration <16hex>/ (0700) with token (0600) and the socket `s` that ssh -R must create. `mcp-forward register` reads the token (64 hex) on stdin and prints {"socket":...}; unregister drops dir+token but keeps names so agents keep their local-* proxies. Agents restart only when names/tools change (ledger meta localmcp.restart.<id>, handled in restale::apply_local_mcp_changes).

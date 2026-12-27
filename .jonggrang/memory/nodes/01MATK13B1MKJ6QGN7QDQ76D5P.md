---
id: 01MATK13B1MKJ6QGN7QDQ76D5P
kind: module
title: 'Local MCP registry API: localmcp::store (Registry/Entry/Scope/Transport/Forwarded)'
about:
- crates/jg-cli/src/localmcp/**
- crates/jg-cli/src/localmcp.rs
- crates/jg-cli/src/remote.rs
- crates/jg-cli/src/remote/**
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-store
  branch: master
created: 2026-12-27T01:49:47Z
---

Registry::load/save(path) with store::default_path(); Registry::forwarded(machine_label, session) yields enabled+in-scope entries; Entry::forwarded_view() is the only data allowed to reach a server (name + tools allowlist, empty = all); Entry::allows_tool for the guard. probe::command(&Transport) builds the local stdio Command (user env + entry env + cwd), probe::probe runs initialize+tools/list. Bridge/guard tasks should reuse these, not reparse the TOML.

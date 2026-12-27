---
id: 01MATK13B251QHS1DCDZSAKM0S
kind: convention
title: '`jonggrang machine mcp …` is parsed by localmcp::McpCli, not candi'
about:
- crates/jg-cli/src/localmcp.rs
- crates/jg-cli/src/remote.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-store
  branch: master
created: 2026-12-27T01:49:47Z
---

remote::machine intercepts args[0]=="mcp" and calls localmcp::run_args, which uses McpCli::try_parse_from with bin name "jonggrang machine mcp" (so --help reads right). Every other `machine` word still goes to candi. Add new mcp subcommands to McpCmd in localmcp.rs.

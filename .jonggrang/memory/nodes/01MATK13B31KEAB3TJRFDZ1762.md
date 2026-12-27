---
id: 01MATK13B31KEAB3TJRFDZ1762
kind: fact
title: '`jonggrang __fake-mcp [--tools a,b]` is a hidden stdio MCP server for tests/e2e'
about:
- crates/jg-cli/src/localmcp/fake.rs
- crates/jg-cli/tests/**
- e2e/**
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-store
  branch: master
created: 2026-12-27T01:49:47Z
---

Answers initialize, ping, tools/list, tools/call (echo args; tool `env` returns the env var named by arguments.name, handy to prove env forwarding). Default tools echo,env. Integration tests use env!("CARGO_BIN_EXE_jonggrang") __fake-mcp as the command; see crates/jg-cli/tests/local_mcp.rs.

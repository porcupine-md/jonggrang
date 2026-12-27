---
id: 01MATQCDF6ZRSZ5PQN54C83GVW
kind: decision
title: Local MCP confirm is decided only on the user's machine (bridge + Broker), never in the server hook
about:
- crates/jg-cli/src/localmcp/**
- crates/jg-hook/src/localmcp.rs
- crates/jg-hook/src/decide.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-confirm-2
  branch: master
created: 2026-12-27T03:05:52Z
---

Agents run as the server's OS user and can bypass the hook (run mcp-proxy from bash, write files in the 0700 runtime dir). So the bridge holds tools/call of confirm entries and asks localmcp::confirm::Broker; grants live in Broker memory keyed on (entry, tool). Agent/task from the proxy hello (wire::Caller) are display-only. Never reintroduce server-side grants or a hook confirm wait (double prompt).

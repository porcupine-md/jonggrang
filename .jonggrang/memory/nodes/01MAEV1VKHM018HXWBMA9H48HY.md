---
id: 01MAEV1VKHM018HXWBMA9H48HY
kind: gotcha
title: New MCP tool params need a restarted `jonggrang mcp` before agents can send them
about:
- crates/jg-mcp/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t1
  branch: master
created: 2026-12-22T12:19:08Z
---

Running agents keep the MCP server binary they started with; its schema has additionalProperties:false, so a newly added param (e.g. task_done.commit) is rejected/unavailable until the agent session restarts its MCP server.

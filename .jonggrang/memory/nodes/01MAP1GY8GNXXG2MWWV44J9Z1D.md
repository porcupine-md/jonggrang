---
id: 01MAP1GY8GNXXG2MWWV44J9Z1D
kind: gotcha
title: Lead MCP tools failing with 'No such file or directory' = its `jonggrang mcp` predates the (deleted)-suffix fix
about:
- crates/jg-mcp/**
links: []
supersedes: []
by:
  agent: a12
  task: mcp-agent-add-enoent
  branch: master
created: 2026-12-25T07:26:54Z
---

Servers started before 2fa534ad spawn current_exe(), which is '…/jonggrang (deleted)' after a reinstall. The lead is never auto-restarted, so it keeps the old code. Fix: /mcp in the lead's Claude Code. Spawning now goes through jg-mcp run_exe(), which falls back to `jonggrang` on PATH and names the paths in the error. Check it with: readlink /proc/<mcp pid>/exe and that process's start time against the commit.

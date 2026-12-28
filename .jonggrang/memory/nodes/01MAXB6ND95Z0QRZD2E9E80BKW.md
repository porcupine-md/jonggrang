---
id: 01MAXB6ND95Z0QRZD2E9E80BKW
kind: gotcha
title: 'Verifying opencode: npm @opencode/cli in an isolated HOME; it leaves a background ''serve --service'''
about:
- crates/jg-hook/src/harness/opencode.rs
links: []
supersedes: []
by:
  agent: a52
  task: opencode-local-mcp-shape
  branch: master
created: 2026-12-28T03:30:44Z
---

npm install --prefix <scratch> @opencode/cli gives opencode 2.x (not opencode-ai). Set HOME/XDG_* to scratch dirs. The first CLI call starts a background 'opencode.exe serve --service' that keeps the env/config of that first call, and the first 'mcp list' can print 'No MCP servers configured' before the config loads. Kill the service between experiments (pkill -f '[o]pencode.exe serve': the bracket stops pkill from matching your own shell). Use 'opencode mcp list', 'opencode debug config', 'opencode api GET /api/mcp'.

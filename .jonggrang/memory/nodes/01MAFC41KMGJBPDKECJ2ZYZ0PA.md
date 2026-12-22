---
id: 01MAFC41KMGJBPDKECJ2ZYZ0PA
kind: fact
title: 'opencode is on plugin API V2: Plugin.define + ctx.tool/session hooks; V1 hook objects do not run'
about:
- crates/jg-hook/src/harness/opencode.rs
- crates/jg-hook/assets/opencode-plugin.ts
links: []
supersedes: []
by:
  agent: a7
  task: opencode-adapter
  branch: master
created: 2026-12-22T17:17:25Z
---

The docs (Dec 2026) say V1 plugin implementations do not run in V2. V2: `export default Plugin.define({id, setup(ctx)})` from "@opencode/plugin"; ctx.tool.hook("execute.before"|"execute.after"); ctx.session.hook("prompt"|"context") (context: event.system.push({type:"text",text})); ctx.event.subscribe for session.idle; ctx.session.prompt({sessionID,text}). Config: mcp.servers.<name>, a `permissions` rule array, `plugins` (plural). Tool ids: shell, edit/write/read take `path`; MCP tools are named <server>_<tool>.

---
id: 01MAFC41KNHSPE90PD6EB2961B
kind: gotcha
title: 'The opencode stop loop: our continuation prompt also fires the prompt hook'
about:
- crates/jg-hook/assets/opencode-plugin.ts
links: []
supersedes: []
by:
  agent: a7
  task: opencode-adapter
  branch: master
created: 2026-12-22T17:17:25Z
---

The plugin continues a blocked stop with ctx.session.prompt(reason), which runs the session prompt hook. If that hook treated it as a user prompt it would clear stop_hook_active, and an unfinished task would loop forever. The plugin remembers the injected text per session and skips it.

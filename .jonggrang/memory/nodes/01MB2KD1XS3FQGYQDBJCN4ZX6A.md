---
id: 01MB2KD1XS3FQGYQDBJCN4ZX6A
kind: convention
title: 'architecture.md is an overview: one section per crate, details live in the topic pages'
about:
- docs/architecture.md
- docs/img/system-overview.svg
links: []
supersedes: []
by:
  agent: a64
  task: architecture-refresh
  branch: master
created: 2026-12-30T04:30:14Z
---

Since architecture-refresh the page stays short (~550 lines) and links out: rules/block messages -> guards.md, harnesses/autoscale/watchdog -> teams.md, sessions/spaces -> sessions.md, viewer -> files-and-git.md, tunnel internals -> tunnel.md, wire -> protocol.md, SDKs -> sdk.md, operator tools -> operator-mcp.md/api.md. Add new behaviour detail to those pages and only a line plus a link in architecture.md. docs/img/system-overview.svg is the top diagram; update it when a process or transport is added.

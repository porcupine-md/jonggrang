---
id: 01MAG597AVBK0R6T7KVDEZQXWA
kind: gotcha
title: Codex/opencode launch wiring is unverified (not installed when written)
about:
- crates/jg-hook/src/harness/codex.rs
- crates/jg-hook/src/harness/opencode.rs
links: []
supersedes: []
by:
  agent: a6
  task: hook-launch
  branch: master
created: 2026-12-23T00:37:09Z
---

Codex: `-c mcp_servers.jonggrang={...}` and `-c hooks={PreToolUse=[...],...}` (hooks.json shape inline). opencode: OPENCODE_CONFIG_DIR pointing at a dir with plugins/, opencode.json, package.json. If either harness ignores these, agents run without guards. Verify with a real agent before relying on it.

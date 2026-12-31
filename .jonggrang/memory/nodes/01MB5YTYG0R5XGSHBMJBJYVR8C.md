---
id: 01MB5YTYG0R5XGSHBMJBJYVR8C
kind: gotcha
title: Regenerate shared generated files (docs/api, SDK bindings) against HEAD + your files, not the shared tree
about:
- docs/api/**
- docs/api.md
- crates/jonggrang-sdk/src/api/**
- sdk/c/src/jg_api.*
- crates/jg-mcp/src/operator_spec.rs
links: []
supersedes: []
by:
  agent: a89
  task: t22
  branch: master
created: 2026-12-31T11:47:47Z
---

The gate runs in an isolated copy (HEAD + your task's leased files). In the shared tree other tasks' uncommitted operator tools are in tool_defs_all, so JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec and gen_api.py write their tools in and the isolated gate fails as stale. Build a copy with `git archive HEAD | tar -x -C <scratch>`, copy your files in, regenerate there (own CARGO_TARGET_DIR), and copy the generated files back.

---
id: 01MAHFBGNAY91KCC14TTS0851C
kind: decision
title: '`jonggrang mcp` without JG_AGENT takes the agent from an ancestor process; role from the ledger row'
about:
- crates/jg-cli/src/link.rs
- crates/jg-cli/src/pane.rs
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a13
  task: mcp-ancestor-identity
  branch: master
created: 2026-12-23T12:52:24Z
---

mcp_identity in crates/jg-cli/src/link.rs: explicit --agent/JG_AGENT/JG_ROLE win; else pane::ancestor_context(root); if none and the root came from the cwd (no JG_ROOT), pane::ancestor_context_any() and its JG_ROOT becomes the root. Role: ledger get_agent(...).role, else the ancestor's JG_ROLE. Never from tool args.

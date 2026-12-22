---
id: 01MAEV7Y4G7FV2969DHCA2XNPG
kind: decision
title: Context use gates nothing; CONTEXT_WARN is display-only
about:
- crates/jg-proto/src/lib.rs
- crates/jg-core/src/lib.rs
- crates/jg-hook/src/decide.rs
- crates/jg-mcp/**
- crates/jg-cli/src/style.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: t2
  branch: master
created: 2026-12-22T12:22:27Z
---

Decision 2026-12-22: the harness (Claude Code auto-compact, pi) owns compaction. done no longer refuses on context, the context-gate hook policy is gone, heartbeat just returns "ok". jg_proto::CONTEXT_LIMIT was renamed CONTEXT_WARN (0.85) and only colors the context bar in style.rs/tui.rs. Do not reintroduce a context refusal: agents can't /compact themselves, so it deadlocks (view-wrap-scroll was blocked 3x).

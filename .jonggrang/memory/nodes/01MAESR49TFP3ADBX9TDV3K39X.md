---
id: 01MAESR49TFP3ADBX9TDV3K39X
kind: module
title: Agent liveness lives in jg-runtime::live (PaneLive, PaneProbe, live_view, shown_status)
about:
- crates/jg-runtime/**
- crates/jg-mcp/**
- crates/jg-cli/src/engine.rs
- crates/jg-cli/src/link.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: mcp-liveness
  branch: master
created: 2026-12-22T11:56:20Z
---

Board, watch, `jonggrang link list` and MCP link_list all derive agent status via jg_runtime::live_view + shown_status (closed pane → "gone", live pane → candi status, unknown → ledger status). jg-cli engine.rs re-exports PaneLive and wraps live_view for Option<&Candi>. Change the rule there only, never duplicate it.

---
id: 01MAZQXBAYZWGB3B31QHDE0BZC
kind: gotcha
title: SDK maps code-1 refusals to typed errors by the daemon's reason text
about:
- crates/jonggrang-sdk/src/error.rs
- crates/jg-tunnel/src/mode.rs
- crates/jg-tunnel/src/daemon.rs
- crates/jg-mcp/src/operator.rs
links: []
supersedes: []
by:
  agent: a55
  task: sdk-rust
  branch: master
created: 2026-12-29T01:51:19Z
---

jonggrang_sdk::error::classify_close looks for 'not paired', 'pairing expired', 'needs mode', 'read-only devices', 'unknown stream kind', and tool_error for 'runs in read-only mode'. Rewording those refusal strings in jg-tunnel mode.rs/daemon.rs or jg-mcp operator.rs downgrades the SDK's NotPaired/ModeTooLow to a generic Refused/Tool error; update error.rs and its tests too.

---
id: 01MAZTYEH0NTZZRQWKJEM0MD1C
kind: gotcha
title: 'Host sends a WebSocket close frame right after the last lite record: deliver buffered messages first'
about:
- crates/jonggrang-sdk/src/lite.rs
links: []
supersedes: []
by:
  agent: a55
  task: t18
  branch: master
created: 2026-12-29T02:44:21Z
---

The SDK's MsgReader marks ws_closed and returns pending messages before EOF; erroring on the close frame lost the pair reply over WebSocket.

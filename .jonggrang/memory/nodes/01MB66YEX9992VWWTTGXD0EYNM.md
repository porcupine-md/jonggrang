---
id: 01MB66YEX9992VWWTTGXD0EYNM
kind: gotcha
title: Push sinks are registered before events/subscribe is sent; read loop clears them at stream end
about:
- crates/jonggrang-sdk/src/operator.rs
links: []
supersedes: []
by:
  agent: a94
  task: t28
  branch: master
created: 2026-12-31T14:09:31Z
---

The server may send notifications/jonggrang/events before the subscribe response is read, so the sink (keyed by the SDK-chosen sdk-<n> id) must exist first. read_loop takes the sinks map on EOF so push streams end with a Closed error instead of hanging.

---
id: 01MB8RN5EA0E19M2QFS3ZTSWN3
kind: decision
title: 'Lite multiplexing: FLAG_MUX in Hello/Reply, stream 0 = Hello stream in type-0 data, host echoes open to accept'
about:
- crates/jonggrang-sdk-core/src/lite.rs
- crates/jg-tunnel/src/lite.rs
- crates/jonggrang-sdk/src/lite.rs
- docs/protocol.md
links: []
supersedes: []
by:
  agent: a102
  task: lite-terminal-detach
  branch: master
created: 2027-01-01T13:57:30Z
---

Records 2 open/3 stream data/4 stream close (stream u32 BE). Host grants mux only for operator/term/pane. An accept is the echoed open record, sent before any stream data; a refusal is a stream close with code 1. Stream ids must increase (a reused id closes the connection). The SDK relies on the echo so open refusals stay typed dial errors.

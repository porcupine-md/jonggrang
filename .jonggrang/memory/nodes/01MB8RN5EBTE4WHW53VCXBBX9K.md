---
id: 01MB8RN5EBTE4WHW53VCXBBX9K
kind: gotcha
title: 'Mux pumps must never block on one stream: per-stream feeder task with an unbounded queue'
about:
- crates/jg-tunnel/src/lite.rs
- crates/jonggrang-sdk/src/lite.rs
links: []
supersedes: []
by:
  agent: a102
  task: lite-terminal-detach
  branch: master
created: 2027-01-01T13:57:30Z
---

If the pump write_all'd into a stream's duplex directly, a handler blocked writing output would deadlock every stream. Both the host (jg-tunnel mux_start) and the SDK (Slot::start) use a feeder task plus a reader task per stream; the host caps queued input at MUX_MAX_QUEUED.

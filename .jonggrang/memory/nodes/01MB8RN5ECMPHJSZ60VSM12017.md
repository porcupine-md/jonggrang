---
id: 01MB8RN5ECMPHJSZ60VSM12017
kind: fact
title: jonggrang-sdk shares one lite mux connection per (device pubkey, host, addr) via a global weak registry
about:
- crates/jonggrang-sdk/src/lite.rs
- crates/jonggrang-sdk/src/client.rs
links: []
supersedes: []
by:
  agent: a102
  task: lite-terminal-detach
  branch: master
created: 2027-01-01T13:57:30Z
---

MUXES in jonggrang-sdk/src/lite.rs. The connection closes when its last StreamGuard drops. If the pump is gone (cmd channel closed), dial falls back to a fresh connection. Pair streams never multiplex.

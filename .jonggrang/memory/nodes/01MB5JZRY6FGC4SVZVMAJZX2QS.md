---
id: 01MB5JZRY6FGC4SVZVMAJZX2QS
kind: gotcha
title: 'Links::enforce(store, started: &HashMap<String, Peer>) compares mode AND projects of each link''s snapshot'
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon.rs
links: []
supersedes:
- 01MB5JN9WF7AAAV46HFJ21BZH1
by:
  agent: a80
  task: peer-core
  branch: master
created: 2026-12-31T08:20:43Z
---

Pass each live link's LinkCtx.peer as it was at link start. Changed granted mode -> 'mode changed', changed projects -> 'scope changed' (both CLOSE_MODE_CHANGED); missing/expired -> CLOSE_REVOKED.

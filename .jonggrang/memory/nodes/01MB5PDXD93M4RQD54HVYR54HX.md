---
id: 01MB5PDXD93M4RQD54HVYR54HX
kind: decision
title: 'Peer seq gaps are healed by link resync: the first envelope of each link rebases the receiver'
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-link/src/peer.rs
links: []
supersedes: []
by:
  agent: a84
  task: peer-review-fixes
  branch: master
created: 2026-12-31T09:20:52Z
---

run_link always resends from the sender's lowest unacked seq, so PeerState::link_up sets RecvState.resync and the first envelope moves last_seq to its seq-1 (dropping held envelopes below it). A sender that sees a gap mid-link (e.seq > sent_upto+1) stops sending, waits for in_flight to empty, then ends the link with Lost("seq N is gone…"). This beat per-(peer, project) sequencing, which would need a wire change. LedgerPeerIo also refuses (PROJECT_GONE) the numbered rows of a root that left roots(), so they never come back at an old seq.

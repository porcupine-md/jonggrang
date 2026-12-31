---
id: 01MB5PDXDAMMR23GYTX3CK8NT7
kind: convention
title: PeerStore::remove leaves a tombstone; removed keys are refused with CLOSE_REVOKED
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon/peers.rs
- crates/jg-tunnel/src/lite.rs
links: []
supersedes: []
by:
  agent: a84
  task: peer-review-fixes
  branch: master
created: 2026-12-31T09:20:52Z
---

peers.json has `removed` rows (id, name, at; capped by MAX_REMOVED), and upsert clears them. Use PeerStore::refusal_code(id) whenever you refuse a peer-stream key (iroh handle_peer_conn, lite verdict). The dialer recognises it with daemon/peers.rs revoked_by_peer(err) (an iroh close code, or a typed lite LiteError::Refused) and calls peer_revoked_us. lite::dial_stream must keep the LiteError typed (anyhow::Error::new), not a string.

---
id: 01MB5JN9WDTQENVV5VX6YGH985
kind: decision
title: Peer stream is a raw ALPN (peer::PEER_ALPN), not a StreamKind; bind with Tunnel::bind_alpns
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon.rs
- crates/jg-tunnel/src/lib.rs
links: []
supersedes: []
by:
  agent: a80
  task: peer-core
  branch: master
created: 2026-12-31T08:14:59Z
---

Adding StreamKind::Peer would change sdk-core and every SDK's kind list. The daemon binds with Tunnel::bind_alpns(key, cfg, ports, vec![PEER_ALPN.to_vec()]) and must route conn.alpn()==PEER_ALPN itself before StreamKind::from_alpn (handle_conn currently closes unknown ALPNs). Tunnel::accept still refuses it. Policy: check_peer_alpn (peers.json only, devices refused) and check_device_kind (a peers key may open only pair).

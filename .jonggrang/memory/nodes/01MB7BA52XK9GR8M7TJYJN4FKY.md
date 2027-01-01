---
id: 01MB7BA52XK9GR8M7TJYJN4FKY
kind: gotcha
title: run_link answers a revoke bye with Bye{CLOSE_DONE, REVOKE_ACK}; deliver_revoke also accepts a clean EOF
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon/peers.rs
- crates/jg-tunnel/src/lite.rs
links: []
supersedes: []
by:
  agent: a100
  task: peer-revoke-reach
  branch: master
created: 2027-01-01T00:45:03Z
---

The delivery dial (peer::deliver_revoke) does hello, then bye CLOSE_REVOKED, then reads past other lines until a CLOSE_DONE bye or clean end; any other bye is not an ack. Refusals that mean 'nothing to deliver' are matched on peer::REFUSED_REVOKED / REFUSED_UNKNOWN reason prefixes with CLOSE_REFUSED (or CLOSE_REVOKED): keep check_peer_alpn using those constants.

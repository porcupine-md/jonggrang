---
id: 01MB5M904DB4QNQ2W7C2XGGQV1
kind: gotcha
title: jg-mcp tests must never read the real peers.json or create a ledger in cwd
about:
- crates/jg-mcp/src/tools_peer.rs
- crates/jg-mcp/src/tests*.rs
links: []
supersedes: []
by:
  agent: a80
  task: peer-messages
  branch: master
created: 2026-12-31T08:43:13Z
---

tools_peer::peers_file() returns only the TEST_PEERS thread-local under cfg(test); peer_rows opens a ledger only when db_path(root) exists (FakeLedger root defaults to "").

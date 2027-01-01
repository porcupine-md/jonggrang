---
id: 01MB7F542K2HXXTQEZ0XKA36DX
kind: fact
title: Offline revoke in e2e relies on the real 30 s first retry (no knob)
about:
- e2e/51-peers-lifecycle.yaml
- crates/jg-tunnel/src/daemon/peers.rs
links: []
supersedes: []
by:
  agent: a99
  task: peer-full-e2e-docs-2
  branch: master
created: 2027-01-01T01:52:12Z
---

RevokeRetry {first 30s, max 1h, window 7d} is only settable in code (tests). e2e peers-lifecycle waits up to 150 s for B to show 'revoked by peer' after it restarts; the daemon rebinds its saved iroh port (ports.json) so A's last-known address still works. Full suite at this commit: 45 passed, 5 skipped, 1 known (redteam-open).

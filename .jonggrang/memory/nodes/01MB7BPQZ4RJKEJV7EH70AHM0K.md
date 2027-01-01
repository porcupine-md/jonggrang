---
id: 01MB7BPQZ4RJKEJV7EH70AHM0K
kind: fact
title: peers.outbox_expiry is read per call from jonggrang.yaml (peermsg::outbox_expiry); a bad value means 7d
about:
- crates/jg-core/src/peermsg.rs
- docs/config.md
links: []
supersedes: []
by:
  agent: a99
  task: peer-outbox-expiry
  branch: master
created: 2027-01-01T00:51:55Z
---

Accepts 45s/90m/12h/7d/2w, sums like 1h30m, a bare number of seconds; 0 or never disables. Documented in docs/config.md#peers, the page for jonggrang.yaml keys outside the team layout.

---
id: 01MB5JN9WF7AAAV46HFJ21BZH1
kind: gotcha
title: 'Links::register: lower host id''s dial wins; a losing register returns None and the caller must close that conn'
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon.rs
links: []
supersedes: []
by:
  agent: a80
  task: peer-core
  branch: master
created: 2026-12-31T08:14:59Z
---

Both sides compute winner = min(local, peer) so they keep the same connection. A redial by the same dialer replaces the old link (old gets a close signal). Links::enforce(store, modes) closes removed/expired peers with CLOSE_REVOKED and changed granted mode with CLOSE_MODE_CHANGED; the link sends the code as a bye so the other side learns revoked vs mode change.

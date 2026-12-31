---
id: 01MB6361AH5B5DHKZA62AVMW78
kind: module
title: Lite serves operator, pair, term and pane through the iroh handlers (serve_operator/serve_term/serve_pane)
about:
- crates/jg-tunnel/src/lite.rs
- crates/jg-tunnel/src/daemon.rs
- crates/jg-cli/src/mcpspec.rs
links: []
supersedes: []
by:
  agent: a88
  task: t24
  branch: master
created: 2026-12-31T13:03:45Z
---

lite.rs handshake maps those kinds to Accepted::Device(dev, kind) after check_not_peer + check_kind(mode, kind, false); pump registers the Conn with that kind (enforce/revoke/mode change close it) and lite::serve_device dispatches after the stream header. daemon::serve_term(d, dev, r: AsyncBufRead+Send+'static, w) reads the TermRequest and does the scope check; iroh handle_stream calls it too. Adding another kind to lite = add it to that match + serve_device + mcpspec kind_row lite flag (protocol.lite.kinds is derived from kind_row).

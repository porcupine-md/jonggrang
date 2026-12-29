---
id: 01MAZHWMWJK8AT5X3F23W02VVE
kind: gotcha
title: 'iroh 1.x: unaccepted ALPN connections hang until the host calls accept()'
about:
- crates/jg-tunnel/**
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-spike
  branch: master
created: 2026-12-29T00:06:05Z
---

A connection on an ALPN the host does not list sits in the accept queue and is refused only when the host calls Endpoint::accept(); without a running accept loop the client waits ~30 s for the handshake timeout. The tunnel daemon must always run an accept loop. Also RecvStream::read_to_end(limit)/write_all are inherent and shadow tokio's AsyncReadExt/AsyncWriteExt methods.

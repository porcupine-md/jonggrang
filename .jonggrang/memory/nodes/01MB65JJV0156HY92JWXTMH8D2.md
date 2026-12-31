---
id: 01MB65JJV0156HY92JWXTMH8D2
kind: decision
title: 'TS/Python SDKs read iroh pairing URIs that carry lite addr/ws: host id from the ticket JSON `id`'
about:
- sdk/ts/src/pairuri.ts
- sdk/python/src/jonggrang_sdk/pairuri.py
- sdk/ts/src/client.ts
- sdk/python/src/jonggrang_sdk/client.py
- crates/jonggrang-sdk-core/src/pair_uri.rs
links: []
supersedes: []
by:
  agent: a90
  task: t25
  branch: master
created: 2026-12-31T13:45:33Z
---

jgt1 tickets are base32 (no pad, lowercase) of the EndpointAddr JSON; its `id` is the host's ed25519 key in hex, the same key as the lite Noise host key. TS/Py pair over the URI's addr/ws and store an `iroh` machine with `lite: [...]`; connect/operator() fall back to those in order. An iroh URI without addr/ws still fails with 'needs an iroh client' (vectors rely on it).

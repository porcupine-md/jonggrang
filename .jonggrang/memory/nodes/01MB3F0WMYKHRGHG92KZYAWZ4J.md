---
id: 01MB3F0WMYKHRGHG92KZYAWZ4J
kind: convention
title: Pairing URI changes need the shared vectors and all four parsers updated together
about:
- crates/jonggrang-sdk-core/src/pair_uri.rs
- sdk/ts/src/pairuri.ts
- sdk/python/src/jonggrang_sdk/pairuri.py
- sdk/c/src/jg_pair_uri.c
- docs/api/pair-uri-vectors.json
- crates/jg-cli/src/tunnel.rs
links: []
supersedes: []
by:
  agent: a68
  task: tunnel-pair-qr
  branch: master
created: 2026-12-30T12:32:56Z
---

docs/api/pair-uri-vectors.json is read by crates/jonggrang-sdk/tests/pair_uri.rs, sdk/ts/test/unit.test.mjs, sdk/python/tests/test_unit.py and sdk/c/tests/test_pair_uri.c (make unit). The Rust writer is jonggrang-sdk-core/src/pair_uri.rs; jg-cli builds the URI in tunnel.rs pair_uri(). `expires` in the URI is the one-time code's expiry, not the pairing's.

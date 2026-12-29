---
id: 01MB0H53QGJXPGAPRZ5C265ED8
kind: convention
title: SDK integration tests start crates/jg-tunnel/examples/lite_host.rs, not `tunnel up`
about:
- sdk/**
- crates/jg-tunnel/examples/**
links: []
supersedes: []
by:
  agent: a62
  task: sdk-python
  branch: master
created: 2026-12-29T09:12:28Z
---

cargo build -p jg-tunnel --example lite_host; run it with --dir <tmp>/tunnel --exe target/debug/jonggrang --project <tmp proj> in a sandbox HOME/XDG with JG_*/CANDI_* stripped. The first stdout line is {event:ready,addr,host_id}. stdin takes `pair <mode> [deny]` (answers offer, then approved/denied), `mode <device> <mode>` (live streams get code 3), `revoke <device>` (code 2) and `quit` (no reply: don't wait for one). sdk/python/tests/test_integration.py shows the setup.

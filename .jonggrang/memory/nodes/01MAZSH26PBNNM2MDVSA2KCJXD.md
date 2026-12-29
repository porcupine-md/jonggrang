---
id: 01MAZSH26PBNNM2MDVSA2KCJXD
kind: fact
title: Lite transport serves only operator and pair streams; ctl pair with lite:true adds host_id and lite addrs
about:
- crates/jg-tunnel/src/lite.rs
- crates/jg-tunnel/src/ctl.rs
- crates/jonggrang-sdk/**
links: []
supersedes: []
by:
  agent: a56
  task: tunnel-lite
  branch: master
created: 2026-12-29T02:19:34Z
---

Other kinds are refused in the Noise Reply with code 1 'the <kind> stream is not served on the lite transport'. ctl pair op with "lite":true errors when the daemon runs without --lite; otherwise its first answer carries host_id (iroh endpoint id) and lite (dial addresses, unspecified binds expanded to LAN addrs by Daemon::lite_dial_addrs).

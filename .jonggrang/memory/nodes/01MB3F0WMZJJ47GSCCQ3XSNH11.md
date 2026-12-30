---
id: 01MB3F0WMZJJ47GSCCQ3XSNH11
kind: gotcha
title: A full iroh ticket makes the pairing QR too wide for 80 columns; the URI uses Ticket::compact(2)
about:
- crates/jg-cli/src/tunnel/qr.rs
- crates/jg-tunnel/src/lib.rs
links: []
supersedes: []
by:
  agent: a68
  task: tunnel-pair-qr
  branch: master
created: 2026-12-30T12:32:56Z
---

A ticket with relay + 4 addresses is ~400 chars; the URI ~480 B needs QR v15+. tunnel pair puts Ticket::compact(PAIR_URI_IPS=2) (relay + 2 LAN/VPN IPv4 first) in the URI: ~420 B, v13 at low ECC, 73 cols with quiet zone 2. qr::render tries ECC M then L and returns Err(cols) when the terminal is too narrow.

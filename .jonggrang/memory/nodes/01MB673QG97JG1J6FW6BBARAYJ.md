---
id: 01MB673QG97JG1J6FW6BBARAYJ
kind: gotcha
title: TS/Python SDKs decode the host id from iroh tickets themselves; ticket format changes must update them
about:
- sdk/ts/src/pairuri.ts
- sdk/python/src/jonggrang_sdk/pairuri.py
- crates/jg-tunnel/src/lib.rs
- crates/jonggrang-sdk/src/device.rs
links: []
supersedes: []
by:
  agent: a96
  task: t25-2
  branch: master
created: 2026-12-31T14:12:24Z
---

ticketHostId in sdk/ts/src/pairuri.ts and its Python twin in pairuri.py re-implement the jgt1 ticket decoding (lower-case unpadded base32 of the JSON EndpointAddr, field id) to pair over an iroh URI's addr/ws. Changing the ticket format in jg-tunnel or jonggrang-sdk device.rs requires updating both SDKs.

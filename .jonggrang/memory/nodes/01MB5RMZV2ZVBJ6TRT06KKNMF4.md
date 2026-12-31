---
id: 01MB5RMZV2ZVBJ6TRT06KKNMF4
kind: convention
title: Peer e2e probes forge clients from key files, not test flags
about:
- e2e/*peers*.yaml
links: []
supersedes: []
by:
  agent: a85
  task: peer-e2e-docs-3
  branch: master
created: 2026-12-31T09:59:41Z
---

peer-can't-exec: a client dir whose device.key is a copy of B's host.key plus the laptop's machines.json. device-can't-peer: a server dir whose host.key is the laptop's device.key plus a copy of B's peers.json. Keys are hex files, so no product test hooks are needed.

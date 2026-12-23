---
id: 01MAG52BD5S1Z0CG8FTPMZMSQB
kind: gotcha
title: Endpoint gen-1 snapshot still needs two removed keys; snapshot_message injects them
about:
- candi/src/protocol/endpoint.rs
- candi/src/protocol/wire.rs
- candi/src/server/**
links: []
supersedes: []
by:
  agent: a7
  task: candi-drop-update
  branch: master
created: 2026-12-23T00:33:24Z
---

Older endpoint clients deserialize ClientShellSnapshot with required `update_install_command` (String) and the What's-New bool. protocol::endpoint::snapshot_message adds them with neutral values (GEN1_LEGACY_SNAPSHOT_KEYS). Always send snapshots through snapshot_message, never serde_json::to_string(snapshot) directly, and add new snapshot fields only as optional/defaulted.

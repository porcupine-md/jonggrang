---
id: 01MB3D4P8SVH7HK2KK8KDFXVDB
kind: decision
title: 'Tunnel mDNS: hosts advertise, clients only listen; client off switch = set_client_mdns(false) or env JONGGRANG_NO_MDNS'
about:
- crates/jg-tunnel/src/lib.rs
- crates/jg-tunnel/src/daemon.rs
- crates/jg-cli/src/tunnel.rs
links: []
supersedes: []
by:
  agent: a68
  task: tunnel-mdns
  branch: master
created: 2026-12-30T12:00:03Z
---

jg_tunnel::client_config reads client_mdns() (a process-global AtomicBool plus the env var), so ssh-shim, attach and localmcp honour it without a flag. Tests that bind 127.0.0.1 set mdns=false to stay hermetic. When a test checks that dialing by id alone fails, use a fresh endpoint: an endpoint remembers a peer's paths from earlier connections.

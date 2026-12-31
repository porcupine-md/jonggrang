---
id: 01MB4VYNYNEXASSWQA1MEB7NCP
kind: decision
title: Tunnel daemon keeps its UDP ports in tunnel/ports.json and rebinds them on restart
about:
- crates/jg-tunnel/src/daemon.rs
- crates/jg-tunnel/src/lib.rs
- crates/jg-tunnel/src/store.rs
- crates/jg-cli/src/tunnel.rs
links: []
supersedes: []
by:
  agent: a76
  task: tunnel-restart-port
  branch: master
created: 2026-12-31T01:38:10Z
---

Daemon::start loads Ports from TunnelDir::ports(), binds via Tunnel::bind_ports (retry 2s, then random fallback + `port` event), and saves what bound. With a test bind_addr of 127.0.0.1:0 the saved v4 port is used too, so in-process restart tests get the same port back without passing bind_addr. cfg.port (tunnel up --port) is strict: taken = error.

---
id: 01MAZNVFARJKDFK650H3VE7Q4S
kind: decision
title: Local MCP over the tunnel uses an in-process iroh Link, not the ssh-shim
about:
- crates/jg-tunnel/src/fwd.rs
- crates/jg-cli/src/remote/localmcp.rs
- crates/jg-tunnel/src/daemon.rs
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-bridges
  branch: master
created: 2026-12-29T01:15:21Z
---

localmcp::Tunnel wraps jg_tunnel::fwd::Link (own tokio runtime): exec conn for `jonggrang mcp-forward register|unregister` (argv, token on stdin) and a fwd conn for reverse sockets. The shim deliberately does not emulate ssh -M / -O forward. Daemon fwd_root must be set (tunnel up sets it to localmcp::wire::runtime_dir()); without it fwd streams are refused.

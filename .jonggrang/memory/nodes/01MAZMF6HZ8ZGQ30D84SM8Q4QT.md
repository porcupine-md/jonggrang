---
id: 01MAZMF6HZ8ZGQ30D84SM8Q4QT
kind: decision
title: 'attach --transport ssh to a tunnel machine: ssh -G picks candi''s ssh path or ssh -o ProxyCommand as program'
about:
- crates/jg-cli/src/remote.rs
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-ssh
  branch: master
created: 2026-12-29T00:51:10Z
---

remote.rs ssh_via_tunnel: if `ssh -G <machine>` already shows a proxycommand with `tunnel connect … --ssh`, plain candi ssh attach (full features, local MCP). Else candi::set_remote_tunnel_program([ssh, -o, ProxyCommand=…]) which takes candi's tunnel-mode path (no seeding, no localmcp forwards).

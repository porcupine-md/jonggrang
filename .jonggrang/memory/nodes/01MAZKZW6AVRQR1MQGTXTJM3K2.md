---
id: 01MAZKZW6AVRQR1MQGTXTJM3K2
kind: decision
title: 'attach over iroh: candi runs an ssh-compatible program set by candi::set_remote_tunnel_program'
about:
- candi/src/remote/**
- crates/jg-tunnel/src/client.rs
- crates/jg-cli/src/remote.rs
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-attach
  branch: master
created: 2026-12-29T00:42:48Z
---

With the program set (jonggrang tunnel ssh-shim), candi/src/remote/attach/tunnel.rs runs only plain `jonggrang runtime …` commands (session list, status client --json, remote-client-bridge without the printf preamble) and skips platform detection, discovery and seeding. The shim sends plain jonggrang commands as argv so control devices can attach; shell commands need mode full.

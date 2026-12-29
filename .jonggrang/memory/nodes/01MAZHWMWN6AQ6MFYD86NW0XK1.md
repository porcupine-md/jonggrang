---
id: 01MAZHWMWN6AQ6MFYD86NW0XK1
kind: fact
title: Every remote ssh call is a literal Command::new("ssh") in candi attach.rs and jg-cli localmcp.rs
about:
- candi/src/remote/**
- crates/jg-cli/src/remote/**
- docs/tunnel.md
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-spike
  branch: master
created: 2026-12-29T00:06:05Z
---

The ssh-shim plan needs one ssh_program() hook in candi/src/remote/attach.rs (base_command, bridge_connection, authentication_command_with_config, shared_control_command) and in localmcp.rs Ssh; the full argv subset used is tabled in docs/tunnel.md. scp is used only for Windows hosts.

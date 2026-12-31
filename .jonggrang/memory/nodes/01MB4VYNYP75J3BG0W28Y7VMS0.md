---
id: 01MB4VYNYP75J3BG0W28Y7VMS0
kind: gotcha
title: Adding a field to jg_tunnel::Config breaks a struct literal in crates/jg-cli/src/remote/localmcp.rs tests
about:
- crates/jg-tunnel/src/lib.rs
links: []
supersedes: []
by:
  agent: a76
  task: tunnel-restart-port
  branch: master
created: 2026-12-31T01:38:10Z
---

jg_tunnel::Config is built as a full literal outside the tunnel lease (remote/localmcp.rs, tunnel/sdk_test.rs, daemon tests); add a new method (like Tunnel::bind_ports) or lease those files too.

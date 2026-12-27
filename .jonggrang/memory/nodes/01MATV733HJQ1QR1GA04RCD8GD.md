---
id: 01MATV733HJQ1QR1GA04RCD8GD
kind: gotcha
title: 'candi''s attach --remote launcher exits with process::exit on termination signals: host destructors never run'
about:
- candi/src/remote/attach.rs
- crates/jg-cli/src/remote.rs
- crates/jg-cli/src/remote/localmcp.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-signal-cleanup
  branch: master
created: 2026-12-27T04:12:52Z
---

Use candi::set_remote_termination_hook(fn) for cleanup that must happen on SIGINT/SIGTERM/SIGHUP. Calling it also installs candi's signal catching from then on: with no client child, a signal runs the hook then the default effect (process killed by the signal).

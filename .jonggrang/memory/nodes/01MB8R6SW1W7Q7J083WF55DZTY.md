---
id: 01MB8R6SW1W7Q7J083WF55DZTY
kind: fact
title: FEATURES row still owed for machine install (operator_spec.rs was leased elsewhere)
about:
- crates/jg-mcp/src/operator_spec.rs
- docs/api.md
links: []
supersedes: []
by:
  agent: a114
  task: machine-install-remote
  branch: master
created: 2027-01-01T13:49:39Z
---

Add to crates/jg-mcp/src/operator_spec.rs FEATURES: ("Install jonggrang on a remote host", "remote.md", "-", "not remote: it copies a binary and runs it on another machine over the user's own ssh; run `jonggrang machine install` locally"), then regenerate the spec and SDKs.

---
id: 01MB4RNXCK53A8M1SS1E58FNVS
kind: gotcha
title: Restarting an in-process Daemon on the same port needs every handle dropped first
about:
- crates/jg-tunnel/src/daemon/**
links: []
supersedes: []
by:
  agent: a75
  task: tunnel-forward-cp-2
  branch: master
created: 2026-12-31T00:40:56Z
---

Daemon::shutdown closes the endpoint but the UDP socket stays bound while a Daemon clone lives (the test's Host.d included): destructure Host, shutdown, drop(d), then Daemon::start with cfg.bind_addr = the old ticket address (retry briefly). See daemon/tests/fwdcp.rs.

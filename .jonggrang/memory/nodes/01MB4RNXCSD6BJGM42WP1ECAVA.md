---
id: 01MB4RNXCSD6BJGM42WP1ECAVA
kind: module
title: 'Tunnel forward/cp: portfwd.rs (fwd tcp_connect/tcp_listen) and copy.rs (exec CopyGet/CopyPut)'
about:
- crates/jg-tunnel/**
- crates/jg-cli/src/tunnel/**
links: []
supersedes: []
by:
  agent: a75
  task: tunnel-forward-cp-2
  branch: master
created: 2026-12-31T00:40:56Z
---

TCP forwards ride the fwd ALPN as JSON {tcp_connect|tcp_listen}; unix-socket forwards ({listen}) still need fwd_root, TCP ones do not. Copies are exec requests answered by the daemon (copy::serve with HostPolicy: roots = operator_projects else `projects --json`, + drop dir). Tests: daemon/tests/fwdcp.rs (child module of daemon/tests.rs, reuses host_with/offer/join).

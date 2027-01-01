---
id: 01MB8FXCTGP1GP2KHKDNEKGCR3
kind: convention
title: 'Pane streams over JSON-RPC: pane/subscribe -> pane/output notifications; tests inject Operator.pane_open'
about:
- crates/jg-mcp/src/operator_pane_stream.rs
- crates/jg-mcp/src/tests_operator_pool.rs
links: []
supersedes: []
by:
  agent: a102
  task: op-stdio-concurrent
  branch: master
created: 2027-01-01T11:24:42Z
---

operator_pane_stream::subscribe checks the scope, opens candi (op.pane_open in tests, else the live unix socket), reads the first frame synchronously, writes the reply before the snapshot notification, then streams from a detached thread that stops once its id leaves op.streams (unsubscribe/stop_all). FrameReader is shared with the tunnel's binary frame translate().

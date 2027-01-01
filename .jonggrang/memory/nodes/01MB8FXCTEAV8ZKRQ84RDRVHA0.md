---
id: 01MB8FXCTEAV8ZKRQ84RDRVHA0
kind: decision
title: 'stdio operator is concurrent via serve_pool: per-worker Operator instances sharing ConnState'
about:
- crates/jg-mcp/src/operator.rs
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a102
  task: op-stdio-concurrent
  branch: master
created: 2027-01-01T11:24:42Z
---

serve_stdio calls serve_pool(dispatcher op, make(ConnState) -> Operator, 8 workers). Connection-level state (events cursors, client name, granted kinds, confirm counter, in-flight map, write locks, pane streams) is Shared<T> (Arc<Mutex>, RefCell-like borrow()/borrow_mut()/replace()). Per-call fields (touched, verdict, current, rpc_id, last_confirm) and sockets/subs stay per-instance RefCell. A new per-connection field must go into ConnState when the workers need to share it. Never hold two borrow() guards of the same Shared at once: it deadlocks where RefCell would have allowed it.

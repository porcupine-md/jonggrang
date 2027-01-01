---
id: 01MB8DRDZXGTWG3MTQ0KE34XQR
kind: gotcha
title: Agent task_list still says "no tasks"; the operator builds its own [] via Server::task_rows
about:
- crates/jg-mcp/src/lib.rs
- crates/jg-mcp/src/operator_tools.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-leases-task-detail
  branch: master
created: 2027-01-01T10:47:02Z
---

crates/jg-mcp/src/tests.rs and e2e/fake.rs read the agent text. Operator task_list no longer goes through reuse(); it calls srv.task_rows and always prints a JSON array.

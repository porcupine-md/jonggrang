---
id: 01MAW1KP0M0EH9J13ENKDT8QH7
kind: decision
title: 'Operator confirm: broker dir next to the session socket, candi client scans it'
about:
- crates/jg-mcp/src/operator*.rs
- candi/src/client/shell/local_mcp_confirm.rs
links: []
supersedes: []
by:
  agent: a48
  task: operator-confirm
  branch: master
created: 2026-12-27T15:23:51Z
---

jonggrang mcp --operator (control mode) runs crates/jg-mcp/src/operator_confirm.rs Broker in <dir of the session's candi.sock>/operator-confirm/<pid>-<hex>/ (socket `c`, token file `token`). candi's local_mcp_confirm.rs scans that dir every 1s (OPERATOR_SCAN) and keeps one ConfirmLink per broker; asks are keyed (link id, ask id). Wire protocol = local MCP confirm plus kind=operator, why; answers once/detach(=this kind for the connection)/deny; tool10m is not offered and the broker treats it as deny.

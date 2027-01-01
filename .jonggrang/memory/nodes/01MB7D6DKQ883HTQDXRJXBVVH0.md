---
id: 01MB7D6DKQ883HTQDXRJXBVVH0
kind: decision
title: Operator link_send only reaches name@peer; scope check = peer visible in scoped peer_list
about:
- crates/jg-mcp/src/operator_host.rs
- docs/peers.md
links: []
supersedes: []
by:
  agent: a100
  task: peer-operator-api-2
  branch: master
created: 2027-01-01T01:17:58Z
---

operator_host::link_send refuses local agents (use agent_prompt) and any peer not in visible_peers(op) (peer list cut by scope_names). peer_log/link_list filter by the same visible_peers rows: events by device id or name, link-list peer rows by id prefix (link list shows the first 10 chars) plus name.

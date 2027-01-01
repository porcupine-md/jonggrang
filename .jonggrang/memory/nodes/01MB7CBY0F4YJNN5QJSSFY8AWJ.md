---
id: 01MB7CBY0F4YJNN5QJSSFY8AWJ
kind: gotcha
title: 'jg_core PeerRef has no received_agents: peermsg::received_agents reads raw peers.json'
about:
- crates/jg-core/src/peermsg.rs
- crates/jg-mcp/src/tools_peer.rs
- crates/jg-cli/src/link.rs
links: []
supersedes: []
by:
  agent: a100
  task: peer-agent-sharing
  branch: master
created: 2027-01-01T01:03:30Z
---

PeerRef is built literally in many files (peertask.rs, tests); instead of a new field, peermsg::peer_agents(peers_file, p) reads received_agents from the raw JSON and asks the daemon (ctl.sock next to peers.json, op peer_board, project "") for the agents. Used by jg-mcp tools_peer::peer_rows and jg-cli link::peer_rows.

---
id: 01MB6AGK779JAQ1SGC11MJT2SC
kind: gotcha
title: 'Peer scopes (peer list projects/received_projects) hold project NAMES, not paths: filter by name'
about:
- crates/jg-mcp/src/operator_host.rs
- crates/jg-cli/src/peer.rs
links: []
supersedes: []
by:
  agent: a96
  task: api-rule-coverage-2
  branch: master
created: 2026-12-31T15:11:51Z
---

jg-tunnel valid_project forbids '/', so op.cfg.allows(path) cannot match them. operator_host::scope_names gives the in-scope names (projects_list name + path basename); peer_list filters both lists with it and drops a peer left with neither, only when the operator has a project or session limit.

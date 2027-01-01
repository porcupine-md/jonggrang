---
id: 01MB7X5SPJFDRPWSYVMKNG219H
kind: gotcha
title: team_status context_tokens duplicates jg-cli board.rs context_tokens
about:
- crates/jg-mcp/src/operator_tools.rs
- crates/jg-cli/src/board.rs
links: []
supersedes: []
by:
  agent: a104
  task: op-unsupported-context
  branch: master
created: 2027-01-01T05:57:14Z
---

jg-mcp cannot depend on jg-cli, so operator_tools.rs has a copy: tokens = context_used × jg_hook::context_budget(root), only for kind claude. Change both if the formula changes.

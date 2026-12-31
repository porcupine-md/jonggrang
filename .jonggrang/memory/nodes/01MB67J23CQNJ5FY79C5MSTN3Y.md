---
id: 01MB67J23CQNJ5FY79C5MSTN3Y
kind: fact
title: Agent model/effort/profile/focus live in ledger meta (SqliteLedger::agent_model); usage via usage_totals
about:
- crates/jg-mcp/src/operator_tools.rs
- crates/jg-mcp/src/tools_review.rs
- crates/jg-mcp/src/tests_operator.rs
links: []
supersedes: []
by:
  agent: a94
  task: typed-results
  branch: master
created: 2026-12-31T14:20:13Z
---

operator_tools::team_status and review_list take &jg_core::SqliteLedger for agent_model. A reviewer's lane is AgentModel::focus() (default code). Required review lanes are fixed when the task enters approval from the live reviewers' focuses; a reviewer whose focus matches no lane leaves lanes empty.

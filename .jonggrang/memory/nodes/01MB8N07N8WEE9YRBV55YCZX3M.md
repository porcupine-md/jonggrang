---
id: 01MB8N07N8WEE9YRBV55YCZX3M
kind: gotcha
title: team_get fills in team.ask in jg-mcp; keep with_team_ask's default in step with jg-cli's AskConfig
about:
- crates/jg-mcp/src/operator_plan.rs
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a108
  task: api-followups-0-53
  branch: master
created: 2027-01-01T12:53:38Z
---

`jonggrang team show --json` omits `ask:` while it is the default (skip_serializing_if). operator_plan::with_team_ask inserts allow_jonggrang_tools: true when it is missing. If AskConfig gains fields or its default changes in crates/jg-cli/src/team.rs, update with_team_ask and the team_get ToolDoc too.

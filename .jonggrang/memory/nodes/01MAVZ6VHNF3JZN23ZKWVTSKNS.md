---
id: 01MAVZ6VHNF3JZN23ZKWVTSKNS
kind: gotcha
title: Operator CLI calls must drop JG_* and close stdin
about:
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a48
  task: operator-core
  branch: master
created: 2026-12-27T14:41:53Z
---

operator::run_cli runs the jonggrang binary with JG_AGENT/JG_ROLE/JG_ROOT/JG_KIND removed (so it acts as the human, with lead-level rights) and stdin set to null (so `up` never reads the MCP stdin). `up --session S --no-interactive --json` on a team that is already running only focuses its workspace, which is project_open's 'switch to it'. Agents can't run `env -u JG_AGENT jonggrang …` themselves (identity guard); operator mode ignores JG_AGENT anyway.

---
id: 01MAGNVJSCKB8HDHJ6GA04B7DR
kind: decision
title: candi agent names are unique per workspace; `<workspace_id>/<name>` targets one
about:
- candi/src/app/agents.rs
- candi/src/app/terminal_targets.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: space-isolation
  branch: master
created: 2026-12-23T05:26:48Z
---

agent_name_conflicts takes ws_idx. resolve_agent_target/resolve_terminal_target split on '/' (names cannot contain '/'), and a bare name still resolves when unique session-wide, else Ambiguous. orchestrate::candi_name probes `<ws>/<name>` to detect an older per-session candi and only then prefixes the project.

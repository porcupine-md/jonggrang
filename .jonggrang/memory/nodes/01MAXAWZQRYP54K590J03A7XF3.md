---
id: 01MAXAWZQRYP54K590J03A7XF3
kind: decision
title: antigravity writes .agents/ project files at each launch (Strategy::ProjectLaunch), never at init, never migrated
about:
- crates/jg-hook/src/harness/antigravity.rs
- crates/jg-hook/src/harness/mod.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a53
  task: antigravity-harness
  branch: master
created: 2026-12-28T03:25:27Z
---

agy loads hooks/MCP only from ~/.gemini/config or <workspace>/.agents/. ProjectLaunch kinds are excluded from needs_project_files (so init/up --agents don't write .agents into every project) and from migrate (so re-running up doesn't strip running agents' hooks). Forwarded local-<name> servers are synced into .agents/mcp_config.json by harness::sync_project_local_mcp, called from orchestrate::agent_launch_in with None when no forward state (removes stale).

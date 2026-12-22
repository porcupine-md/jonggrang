---
id: 01MAF37M7WSEEMCQ4N3PGRFZSH
kind: gotcha
title: candi refuses agent.rename while launch is pending; rename is ledger-first
about:
- crates/jg-mcp/src/lib.rs
- crates/jg-runtime/src/lib.rs
- crates/jg-cli/src/rename.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: t5
  branch: master
created: 2026-12-22T14:42:05Z
---

Right after agent.start, agent.rename returns agent_launch_pending. rename_and_tell (jg-mcp) now renames in the ledger and sends the broadcast and self message first, then Candi::relabel_agent (pane label, then agent.rename with wait_ready+retry up to RENAME_READY_TIMEOUT 45s). A failure becomes a warning in Renamed.warning, not an error. The CLI also sets the pane title right away.

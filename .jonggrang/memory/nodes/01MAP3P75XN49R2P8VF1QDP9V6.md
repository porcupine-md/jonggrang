---
id: 01MAP3P75XN49R2P8VF1QDP9V6
kind: decision
title: Lead-only CLI commands go through identity::require_lead (ancestor wins); add new ones to main.rs lead_only_command
about:
- crates/jg-cli/src/main.rs
- crates/jg-cli/src/identity.rs
- crates/jg-cli/src/task.rs
- crates/jg-cli/src/agentcmd.rs
links: []
supersedes: []
by:
  agent: a6
  task: cli-lead-only
  branch: master
created: 2026-12-25T08:04:44Z
---

task add/cancel/retry/import call require_lead in task.rs. Agent and team commands are listed in main.rs lead_only_command, checked before dispatch when the project is initialised. A worker or reviewer is refused, and so is an ancestor with no ledger row. The lead and a human (no agent, or an own name that is no agent) pass. Refusals emit identity.refused. A new team-management CLI command must be added there, or a worker can run it from Bash.

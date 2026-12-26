---
id: 01MASD60HV7616GAHG5NW4SQ6T
kind: decision
title: 'task_done refuses stray changes: files changed since claim outside every lease (stray.rs)'
about:
- crates/jg-core/src/stray.rs
- crates/jg-core/src/lib.rs
- crates/jg-mcp/src/lib.rs
- crates/jg-cli/src/task.rs
links: []
supersedes: []
by:
  agent: a38
  task: done-stray-changes
  branch: master
created: 2026-12-26T14:48:22Z
---

next_task stores a snapshot (meta key claim.dirty.<task>, path -> FNV-1a fingerprint) of gate::changed_paths minus .jonggrang/. SqliteLedger::stray lists paths changed now that are new or re-changed since claim, not touched, not under any lease (own or foreign), not the Cargo.lock of an own Cargo.toml. finish_opts refuses (Error::Refused) unless allow_stray has a reason; MCP/CLI run the check before writing learnings. No snapshot (older claim) = no check.

---
id: 01MAHM7BGBH7TSTP117N8M2KED
kind: decision
title: 'Caller identity: one resolver in jg-cli; agent ancestor beats JG_AGENT, role only from the ledger row'
about:
- crates/jg-cli/src/identity.rs
- crates/jg-cli/src/link.rs
- crates/jg-cli/src/pane.rs
- crates/jg-mcp/src/lib.rs
links: []
supersedes:
- 01MAHJCR5CXAY3PZ8JF99EP6DY
by:
  agent: a11
  task: mcp-identity-ancestor-wins
  branch: master
created: 2026-12-23T14:17:31Z
---

Use crate::identity::resolve(root, flag, any_project) and Caller::role(ledger) (crates/jg-cli/src/identity.rs) for any new command that acts as an agent. Never read JG_ROLE for authorization. A mismatch between env and ancestor emits `identity.mismatch`. jg-mcp serve also forces the role from the ledger (ledger_role).

---
id: 01MAEWF5JV16QJSVRQ9X0RPTF5
kind: decision
title: 'Agents: stable id stored everywhere, display name + aliases resolved at the edges'
about:
- crates/jg-proto/src/lib.rs
- crates/jg-core/src/lib.rs
- crates/jg-link/**
links: []
supersedes: []
by:
  agent: worker-1
  task: agent-identity
  branch: master
created: 2026-12-22T12:43:52Z
---

agents table is (id PK, name UNIQUE, aliases JSON). Tasks.assignee, leases.holder, messages sender/recipient, events.agent, waits.agent store the id. register_agent with empty id resolves the name or allocates a<N>; with an id, an unknown JG_AGENT becomes id=name (legacy-style). Old ledgers migrate in SqliteLedger::open (RENAME COLUMN name TO id; name=id). valid_agent_name forbids a<digits> so ids and names never collide.

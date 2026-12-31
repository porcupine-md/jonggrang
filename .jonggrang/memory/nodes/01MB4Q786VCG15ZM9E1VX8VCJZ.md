---
id: 01MB4Q786VCG15ZM9E1VX8VCJZ
kind: gotcha
title: Adding a field to api::schema::PaneInfo/AgentInfo breaks literal constructions in client/** and server/** tests
about:
- candi/src/api/schema/**
links: []
supersedes: []
by:
  agent: a72
  task: candi-osc7501
  branch: master
created: 2026-12-31T00:15:27Z
---

client/shell/tests/mod.rs and server/headless/tests build these structs literally. A new field needs those files too, or a separate method (as pane.program_status did). After schema changes, regenerate candi/docs/next/api/candi-api.schema.json with CANDI_UPDATE_API_SCHEMA=1 cargo test --lib generated_protocol_schema_artifact_is_current.

---
id: 01MB5YPD81A7V963CYQYSPFM6E
kind: gotcha
title: 'New candi socket method: regenerate candi/docs/next/api/candi-api.schema.json'
about:
- candi/src/api/schema/**
- candi/docs/next/api/**
links: []
supersedes: []
by:
  agent: a90
  task: op-pane-stream
  branch: master
created: 2026-12-31T11:45:19Z
---

schema test generated_protocol_schema_artifact_is_current fails otherwise; run CANDI_UPDATE_API_SCHEMA=1 cargo test --lib generated_protocol_schema_artifact_is_current in candi/. Internal-only fields need #[schemars(skip)].

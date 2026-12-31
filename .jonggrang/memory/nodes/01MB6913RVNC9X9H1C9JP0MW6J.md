---
id: 01MB6913RVNC9X9H1C9JP0MW6J
kind: gotcha
title: A new candi API method must also be added to operations.rs's UI-impact test list when its ui flag is true
about:
- candi/src/api/schema.rs
- candi/src/api/schema/**
links: []
supersedes: []
by:
  agent: a94
  task: seen-branch
  branch: master
created: 2026-12-31T14:45:55Z
---

candi/src/api/schema/operations.rs test operation_ui_impact_preserves_existing_classification lists every method with the first define_operations flag true; also regenerate candi/docs/next/api/candi-api.schema.json with CANDI_UPDATE_API_SCHEMA=1 cargo test --lib generated_protocol_schema_artifact_is_current.

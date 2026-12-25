---
id: 01MAPX3A81SCNJF8F72BNWXA1Q
kind: gotcha
title: Changing a candi API schema struct needs the generated schema regenerated
about:
- candi/src/api/schema/**
- candi/docs/next/api/**
links: []
supersedes: []
by:
  agent: a11
  task: shared-session-labels
  branch: master
created: 2026-12-25T15:28:48Z
---

src/api/schema/tests.rs compares candi/docs/next/api/candi-api.schema.json with the code. After editing a schema type run `CANDI_UPDATE_API_SCHEMA=1 cargo test --lib generated_protocol_schema_artifact_is_current` in candi and lease that JSON file.

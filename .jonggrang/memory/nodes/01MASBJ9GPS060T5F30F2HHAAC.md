---
id: 01MASBJ9GPS060T5F30F2HHAAC
kind: convention
title: 'New field on a candi ResponseResult variant: update every test literal and regenerate candi-api.schema.json'
about:
- candi/src/api/schema/**
- candi/src/client/shell/tests/**
- candi/docs/next/api/**
links: []
supersedes: []
by:
  agent: a38
  task: picker-test-literals
  branch: master
created: 2026-12-26T14:20:08Z
---

Test literals of ResponseResult::JonggrangExecResult live in candi/src/client/shell/tests/*.rs and project_picker/tests.rs (grep 'JonggrangExecResult {'). The schema artifact candi/docs/next/api/candi-api.schema.json is checked by generated_protocol_schema_artifact_is_current. Lease all of them up front.

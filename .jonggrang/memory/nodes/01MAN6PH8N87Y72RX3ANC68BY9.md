---
id: 01MAN6PH8N87Y72RX3ANC68BY9
kind: gotcha
title: Changing params of a client-shell method (e.g. workspace.create) fails two candi contract tests
about:
- candi/src/api/schema/**
- candi/src/server/client_commands.rs
links: []
supersedes: []
by:
  agent: a13
  task: branch-close-menu
  branch: master
created: 2026-12-24T23:38:06Z
---

generated_protocol_schema_artifact_is_current: regenerate with CANDI_UPDATE_API_SCHEMA=1 cargo test --lib generated_protocol_schema_artifact_is_current (writes candi/docs/next/api/candi-api.schema.json). advertised_client_shell_method_shapes_stay_at_the_v1_contract: don't edit the v1 fixture; pin the old and new digests for that method in the test, with a comment on why the field is additive.

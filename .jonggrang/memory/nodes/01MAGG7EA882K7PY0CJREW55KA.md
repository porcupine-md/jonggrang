---
id: 01MAGG7EA882K7PY0CJREW55KA
kind: gotcha
title: Adding an API method requires a schema regen and a frozen shape digest
about:
- candi/src/api/schema.rs
- candi/src/api/schema/**
- candi/src/server/client_commands.rs
links: []
supersedes: []
by:
  agent: a6
  task: shell-jonggrang-on-server
  branch: master
created: 2026-12-23T03:48:25Z
---

Regenerate docs/next/api/candi-api.schema.json with CANDI_UPDATE_API_SCHEMA=1 cargo test --lib generated_protocol_schema_artifact_is_current. For a client_shell-advertised method, add an actual.remove("name") digest assert in server/client_commands.rs advertised_client_shell_method_shapes_stay_at_the_v1_contract; never edit tests/fixtures/endpoint-method-shapes-v1.json.

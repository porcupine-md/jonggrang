---
id: 01MAHDK65DBWC3YRKF898ERE50
kind: fact
title: Spec.commands lists each harness's executable names; `jonggrang harness list [--json]` reports PATH/version/integration
about:
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/harnesscmd.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-model-effort
  branch: master
created: 2026-12-23T12:21:39Z
---

candi settings call `harness list --json` server-side (fields kind, available, installed, path, version, integration). Stub harness slots mirror candi's IntegrationTarget list (antigravity runs as `agy`, cursor as `cursor-agent`, kilo also `kilo-code`). Implementing a stub = set available: true in its file and fill its functions.

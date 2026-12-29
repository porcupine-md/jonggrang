---
id: 01MAZW5W8PRV3D3CY67C3VPHN5
kind: gotcha
title: 'e2e `requires:` runs before the sandbox: no E2E_DIR or other E2E_* variables there'
about:
- e2e/**
- crates/jg-cli/src/e2e.rs
links: []
supersedes: []
by:
  agent: a56
  task: sdk-e2e-2
  branch: master
created: 2026-12-29T03:05:53Z
---

Check for repo-relative things (built examples, sdk sources) inside the first step and fail there with a clear message. e2e/38-sdk.yaml finds the SDK examples in ${CARGO_TARGET_DIR:-$E2E_DIR/../target}/debug/examples.

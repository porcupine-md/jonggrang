---
id: 01MB4VZTKAZFT44855S3YXFM0V
kind: fact
title: 'Local CI run 2026-12-31 after the snapshot fix: all green'
about:
- .github/workflows/ci.yml
links: []
supersedes: []
by:
  agent: a71
  task: ci-up-snapshot
  branch: master
created: 2026-12-31T01:38:47Z
---

fmt (workspace + candi), clippy -D warnings, cargo test --workspace (1631 passed), candi lib (4014+76 passed), doc links ok, sdk-core no_std thumbv7em build, TS SDK (14 pass), Python SDK (33 pass). Not run locally: the SDK riscv/arm cross checks and the macOS e2e job. A transient fmt diff in jg-tunnel/src/daemon/tests/ports.rs came from another agent's in-progress edit and cleared itself.

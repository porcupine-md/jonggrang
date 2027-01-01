---
id: 01MB9K9NYQ3NCPFTSTG59NHGH1
kind: gotcha
title: 'Release version bump touches files outside the task lease: sdk/c, sdk/esp32-iroh, operator.py, client.ts'
about:
- CHANGELOG.md
- Cargo.toml
- sdk/**
links: []
supersedes: []
by:
  agent: a117
  task: release-0-53-1
  branch: master
created: 2027-01-01T21:43:05Z
---

A jonggrang version bump also has to change sdk/c/library.properties, sdk/c/src/jonggrang.h (JG_SDK_VERSION), sdk/esp32-iroh/Cargo.toml and its Cargo.lock, sdk/python/src/jonggrang_sdk/operator.py (__version__) and sdk/ts/src/client.ts (SDK_VERSION). Release tasks usually do not lease these, so lease_extend them. crates/jonggrang-sdk/tests/data/typed_results.json has a version string that is fixture data: leave it.

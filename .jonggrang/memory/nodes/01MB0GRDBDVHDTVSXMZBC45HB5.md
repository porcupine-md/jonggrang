---
id: 01MB0GRDBDVHDTVSXMZBC45HB5
kind: convention
title: 'SDK typed API is generated: edit gen_api.py, never src/api/generated.rs or sdk/c/src/jg_api.[ch]'
about:
- crates/jonggrang-sdk/**
- sdk/c/**
- docs/api/jonggrang-api.json
links: []
supersedes: []
by:
  agent: a61
  task: sdk-full-api
  branch: master
created: 2026-12-29T09:05:32Z
---

python3 crates/jonggrang-sdk/gen/gen_api.py regenerates Rust + C from docs/api/jonggrang-api.json (make -C sdk/c api too); --check is run by tests/api_coverage.rs, so a spec change without regeneration fails the SDK gate. New enum value sets must be named in ENUMS; typed Rust results are mapped in TYPED (structs in src/api/mod.rs, lenient with `extra`). Slow-tool C timeouts in SLOW.

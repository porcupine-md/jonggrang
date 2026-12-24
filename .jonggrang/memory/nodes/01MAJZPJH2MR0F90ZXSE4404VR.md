---
id: 01MAJZPJH2MR0F90ZXSE4404VR
kind: convention
title: Product is just "Jonggrang"; versions continue from npm line (0.30.0+), never "v2"
about:
- '*.md'
- candi/*.md
- crates/**
- candi/src/**
- Cargo.toml
links: []
supersedes: []
by:
  agent: a11
  task: version-0-30-naming
  branch: master
created: 2026-12-24T02:57:18Z
---

The JS/npm line (<=0.20.2) is dead; the Rust binary started at 0.30.0. Don't write "Jonggrang v2" / "jonggrang v1" in docs or strings; call the old code "the JavaScript line". The version-0-30-naming gate greps for jonggrang ?v[12] / jonggrang 2.

---
id: 01MB5KFXG3QWTG49T3D6GR4TCE
kind: fact
title: 'target/ breakdown 2026-12-31: 40% doubled-rustflags units, 68% test binaries, 82% of a binary debuginfo'
about:
- crates/jg-cli/src/clean.rs
- crates/jg-core/src/gate/**
- .cargo/config.toml
links: []
supersedes: []
by:
  agent: a82
  task: target-growth-2
  branch: master
created: 2026-12-31T08:29:32Z
---

74 GB target/debug/build: rustflags len 4 (doubled) = 31 GB, all from gates run by processes on pre-5dff4af2 binaries. jg-cli: 37 test targets x ~11 variants = profile (test vs clippy check) x rustflags x version bump (a release edits Cargo.toml -> every workspace unit rehashes) x feature set per -p selection (jg-proto [] vs [candi]). Measure by reading build/<pkg>/<hash>/fingerprint/*.json: fields profile, rustflags, features, deps[i][3]; the dep-* file strings show the source Cargo.toml path.

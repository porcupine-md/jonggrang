---
id: 01MAJZZ1TBDBWCSV83B98VMSV6
kind: gotcha
title: Root .cargo/config.toml pack-relative-relocs makes Linux binaries need glibc>=2.36 (GLIBC_ABI_DT_RELR)
about:
- .github/workflows/release.yml
- .cargo/config.toml
- docs/release.md
links: []
supersedes: []
by:
  agent: a13
  task: release-workflow
  branch: master
created: 2026-12-24T03:01:56Z
---

A local build on glibc 2.39 links DT_RELR and requires GLIBC_ABI_DT_RELR. Release builds therefore set RUSTFLAGS on Linux (which replaces config rustflags) and a step fails if objdump -T still shows GLIBC_ABI_DT_RELR. Keep that if you touch the release build or the .cargo config.

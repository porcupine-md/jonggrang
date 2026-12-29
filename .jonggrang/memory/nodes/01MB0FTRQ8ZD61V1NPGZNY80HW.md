---
id: 01MB0FTRQ8ZD61V1NPGZNY80HW
kind: fact
title: No riscv64 release asset for the jonggrang binary yet
about:
- .github/workflows/release.yml
links: []
supersedes: []
by:
  agent: a59
  task: sdk-iroh-portable
  branch: master
created: 2026-12-29T08:49:21Z
---

I skipped the optional step in sdk-iroh-portable: rusqlite bundled and candi need a C cross toolchain for riscv64 (cc-rs passes --target=riscv64-unknown-linux-gnu, which zig cc rejects without a wrapper script), so release.yml needs a cross gcc or a zig wrapper first.

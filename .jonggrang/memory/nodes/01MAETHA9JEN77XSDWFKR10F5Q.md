---
id: 01MAETHA9JEN77XSDWFKR10F5Q
kind: fact
title: 'Hook startup: RELR plus skip-clap is 2.72 ms'
about:
- .cargo/config.toml
- scripts/install.sh
- crates/jg-cli/src/main.rs
links: []
supersedes:
- 01MAESDGPPWB18QV0SAE3QT1VV
by:
  agent: worker-2
  task: hook-startup
  branch: master
created: 2026-12-22T12:10:06Z
---

Interleaved avg of 200 `jonggrang hook pre_tool --agent claude </dev/null` (python subprocess, 2026-12-22): baseline 3.46 ms, -Wl,-z,pack-relative-relocs only 3.36 ms (RELA 1.1 MiB / ~47k relative relocs packed to DT_RELR), RELR plus the main.rs hook fast path (skip clap unless --help/--root/--json) 2.72 ms. The flag lives in .cargo/config.toml for Linux; scripts/install.sh exports RUSTFLAGS without it when cc rejects -z pack-relative-relocs, because a set RUSTFLAGS replaces config rustflags.

---
id: 01MB0JATS91K5QAVSPMC82ZN5B
kind: fact
title: sdk/esp32-iroh image is ~4.0 MB, 97.5% (C6) / 98% (S3) of the 3.9 MB app partition
about:
- sdk/esp32-iroh/**
- crates/jonggrang-sdk/Cargo.toml
links: []
supersedes: []
by:
  agent: a59
  task: sdk-esp32-iroh
  branch: master
created: 2026-12-29T09:33:04Z
---

iroh 1.7 always pulls reqwest/hyper/h2 (relay). tracing max_level_off for espidf saved ~400 KB. Any added dependency may overflow a 4 MB flash; check with `espflash save-image --chip esp32c6 --flash-size 4mb --partition-table partitions.csv <elf> out.bin`.

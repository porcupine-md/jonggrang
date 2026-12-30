---
id: 01MB3D4P8YZKAKP993C2BHBTDN
kind: fact
title: ESP32-C6 firmware with jonggrang-sdk/mdns builds but is ~300 KB too big for the 4 MB partition
about:
- sdk/esp32-iroh/**
- crates/jonggrang-sdk/Cargo.toml
links: []
supersedes: []
by:
  agent: a68
  task: tunnel-mdns
  branch: master
created: 2026-12-30T12:00:03Z
---

Images: 4,026,032 B without mDNS, 4,329,456 B with it; the factory app partition is 4,128,768 B. So esp32-iroh keeps mdns as an opt-in feature. Measure with espflash save-image --chip esp32c6 <elf> out.bin, which errors when the image is too big.

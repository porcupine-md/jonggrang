---
id: 01MB0JATS6HWPNW9TJPR8SW2JM
kind: gotcha
title: 'ESP32 Rust builds: use espup''s esp toolchain, ESP-IDF v5.3.3 + esp-idf-svc 0.51'
about:
- sdk/esp32-iroh/**
links: []
supersedes: []
by:
  agent: a59
  task: sdk-esp32-iroh
  branch: master
created: 2026-12-29T09:33:04Z
---

Stock nightly 2026-12-28's std fails for *-espidf (st_mtime). esp-idf-sys 0.39 (esp-idf-svc 0.54) with ESP-IDF v5.5 fails its libc checks on `flock` (newer newlib declares it, libc crate lacks it). n0's combo works for both C6 and S3. Xtensa needs `. ~/export-esp.sh` (LIBCLANG_PATH). ESP-IDF lives in ~/.espressif (ESP_IDF_TOOLS_INSTALL_DIR=global).

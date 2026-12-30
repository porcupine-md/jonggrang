---
id: 01MB2RZMBX0BBTJSG2GGSXXG36
kind: gotcha
title: 'Release notes: check target claims against the code, not the task goal''s highlight list'
about:
- CHANGELOG.md
links: []
supersedes: []
by:
  agent: a66
  task: release-0-45-0
  branch: master
created: 2026-12-30T06:07:46Z
---

The release-0-45-0 goal listed the ESP32 C6/C3/S3, but sdk/esp32-iroh only builds for the C6 and S3 (.cargo/config.toml). The reviewer rejected the CHANGELOG for repeating the goal. Check each hardware or platform claim against README/config before you write it.

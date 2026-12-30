---
id: 01MB2RA47BJWNX6MBQKP5YEPX4
kind: convention
title: 'Release bump: TS, Python and esp32-iroh SDK versions follow the workspace version since 0.45.0'
about:
- sdk/**
- Cargo.toml
- docs/release.md
links: []
supersedes: []
by:
  agent: a66
  task: release-0-45-0
  branch: master
created: 2026-12-30T05:56:01Z
---

Bump sdk/ts/package.json + package-lock.json (2 spots) + SDK_VERSION in sdk/ts/src/client.ts, sdk/python/pyproject.toml + __version__ in operator.py, sdk/esp32-iroh/Cargo.toml and its own Cargo.lock (esp32-iroh, jonggrang-sdk, jonggrang-sdk-core, jg-tunnel entries; edit by hand, cargo update there needs the esp toolchain). docs/release.md step 1 lists them.

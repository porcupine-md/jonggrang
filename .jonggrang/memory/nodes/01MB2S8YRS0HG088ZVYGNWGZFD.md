---
id: 01MB2S8YRS0HG088ZVYGNWGZFD
kind: fact
title: sdk/esp32-iroh supports only ESP32-C6 and ESP32-S3; the C3 is RV32IMC without atomics
about:
- docs/**
- sdk/esp32-iroh/**
links: []
supersedes: []
by:
  agent: a67
  task: esp32-c3-claims
  branch: master
created: 2026-12-30T06:12:52Z
---

Don't claim C3 support anywhere in the docs or diagrams. Point C3 and other small chips at the C SDK over lite.

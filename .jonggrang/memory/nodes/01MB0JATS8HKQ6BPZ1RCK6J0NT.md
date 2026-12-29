---
id: 01MB0JATS8HKQ6BPZ1RCK6J0NT
kind: gotcha
title: A [[bin]] with harness = false also needs test = false, or `cargo test` runs main()
about:
- sdk/**
links: []
supersedes: []
by:
  agent: a59
  task: sdk-esp32-iroh
  branch: master
created: 2026-12-29T09:33:04Z
---

sdk/esp32-iroh's bin runs the client loop forever; cargo test executed it as a test binary and hung for 30 min.

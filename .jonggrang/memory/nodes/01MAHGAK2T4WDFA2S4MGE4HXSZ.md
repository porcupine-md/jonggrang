---
id: 01MAHGAK2T4WDFA2S4MGE4HXSZ
kind: fact
title: candi crush manifest is unverified; qodercli runs `qoder` only when `qodercli` is not on PATH
about:
- candi/src/detect/**
- crates/jg-cli/src/setup.rs
links: []
supersedes: []
by:
  agent: a7
  task: candi-crush-qoder
  branch: master
created: 2026-12-23T13:09:23Z
---

manifests/crush.toml was written from Crush's source without live pane reads: verify its Permission Required / Thinking rules on a real Crush. qodercli_executable(lookup) picks qodercli, else qoder; doctor uses each harness spec's commands list like `harness list`.

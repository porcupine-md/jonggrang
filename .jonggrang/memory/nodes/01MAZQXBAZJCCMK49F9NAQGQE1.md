---
id: 01MAZQXBAZJCCMK49F9NAQGQE1
kind: gotcha
title: SDK daemon tests use a python3 stand-in operator server via DaemonConfig.exe
about:
- crates/jonggrang-sdk/tests/**
links: []
supersedes: []
by:
  agent: a55
  task: sdk-rust
  branch: master
created: 2026-12-29T01:51:19Z
---

tests/daemon.rs writes a python3 script as cfg.exe (the daemon runs `<exe> mcp --operator --mode M`) and a sh term_cmd. Term test must wait for the first `stty size` output before sending a resize, or the resize races it.

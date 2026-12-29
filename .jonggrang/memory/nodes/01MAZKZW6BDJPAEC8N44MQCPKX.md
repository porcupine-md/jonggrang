---
id: 01MAZKZW6BDJPAEC8N44MQCPKX
kind: gotcha
title: jg-cli unit test binaries live under target/debug/build/jg-cli/<hash>/out/, not deps/
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-attach
  branch: master
created: 2026-12-29T00:42:48Z
---

To find the built jonggrang from a --bins test, walk current_exe().ancestors() looking for a `jonggrang` file; parent().parent() points at the wrong dir and silently skips.

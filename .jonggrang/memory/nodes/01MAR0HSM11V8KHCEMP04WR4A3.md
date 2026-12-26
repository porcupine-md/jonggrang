---
id: 01MAR0HSM11V8KHCEMP04WR4A3
kind: gotcha
title: Gates rerun in an isolated copy share the main checkout's cargo target dir; never hard-code ./target/debug/jonggrang
about:
- e2e/**
- plans/backlog.yaml
links: []
supersedes: []
by:
  agent: a19
  task: bot-e2e-2
  branch: master
created: 2026-12-26T01:48:23Z
---

task_done reruns the gate in an isolated copy where cargo builds into the main checkout's target/ (CARGO_TARGET_DIR), so `./target/debug/jonggrang` is missing there. Use "${CARGO_TARGET_DIR:-target}/debug/jonggrang" in accept commands.

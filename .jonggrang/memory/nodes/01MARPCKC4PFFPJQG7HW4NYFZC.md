---
id: 01MARPCKC4PFFPJQG7HW4NYFZC
kind: decision
title: Gate processes are reaped by a pipe-watching sh that leads the gate's process group (kill -KILL 0)
about:
- crates/jg-core/src/gate.rs
- docs/guards.md
links: []
supersedes: []
by:
  agent: a27
  task: runaway-test-guard
  branch: master
created: 2026-12-26T08:10:01Z
---

gate::run_raw spawns a reaper sh as process-group leader with a stdin pipe only jonggrang holds; the gate sh joins that group. Dropping the pipe (gate done/timeout) or jonggrang dying (kernel closes it) makes the reaper kill the whole group, so no test binary or background server outlives a gate. Chosen over PR_SET_PDEATHSIG, which only reaches the direct child and needs libc. setsid'd processes escape.

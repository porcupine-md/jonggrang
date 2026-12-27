---
id: 01MATM4WNH2SWFJKPCJGB1MNVV
kind: gotcha
title: Probing a child that exits at once can fail the first write with EPIPE before stderr is read
about:
- crates/jg-cli/src/localmcp/probe.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-bridge
  branch: master
created: 2026-12-27T02:09:20Z
---

localmcp/probe.rs: Session::send now polls try_wait (1s) to report the exit status, and stderr_tail waits up to 500ms for the stderr reader thread. Any similar spawn-then-write code should do the same or tests flake under load.

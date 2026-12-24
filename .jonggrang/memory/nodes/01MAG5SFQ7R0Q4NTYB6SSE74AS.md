---
id: 01MAG5SFQ7R0Q4NTYB6SSE74AS
kind: gotcha
title: clone close from inside the clone's session must remove the worktree before server.stop
about:
- crates/jg-cli/src/clone.rs
links: []
supersedes: []
by:
  agent: a6
  task: clone-session
  branch: master
created: 2026-12-23T00:46:02Z
---

server.stop kills every pane of the session, including the one running `jonggrang clone close`. clone::close checks CANDI_SESSION == the clone's session and orders the steps accordingly.

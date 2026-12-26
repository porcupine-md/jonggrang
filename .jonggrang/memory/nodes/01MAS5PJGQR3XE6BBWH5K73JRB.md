---
id: 01MAS5PJGQR3XE6BBWH5K73JRB
kind: decision
title: session move never stops the source session; closes only the team's space
about:
- crates/jg-cli/src/session.rs
- docs/sessions.md
links: []
supersedes: []
by:
  agent: a36
  task: move-session
  branch: master
created: 2026-12-26T12:37:36Z
---

The candi exec job runs as a child of the client's server; stopping that server mid-move kills the job and the client never gets the result. Users stop an empty session with `jonggrang runtime session stop`.

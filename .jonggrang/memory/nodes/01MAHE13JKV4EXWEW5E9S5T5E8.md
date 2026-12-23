---
id: 01MAHE13JKV4EXWEW5E9S5T5E8
kind: decision
title: 'Session management (list/stop/delete) runs on the server as polled jobs: session.* API + session.job.result'
about:
- candi/src/app/api/session_jobs.rs
- candi/src/client/shell/sessions.rs
- candi/src/api/schema/session.rs
links: []
supersedes: []
by:
  agent: a6
  task: session-manager-menu
  branch: master
created: 2026-12-23T12:29:15Z
---

candi/src/app/api/session_jobs.rs runs session.list/stop/delete on threads; clients poll session.job.result (like jonggrang.exec). Every outcome carries the refreshed session list. Stopping the server's own session returns stopping_current=true and the server stops itself after SELF_STOP_DELAY (1.2s), so the client can detach first (ClientShellState.session_detach_requested -> outcome.detach on the next tick). Never do blocking session work on the App main loop: it connects to other sockets and waits for servers to exit.

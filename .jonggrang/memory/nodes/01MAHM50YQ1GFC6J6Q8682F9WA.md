---
id: 01MAHM50YQ1GFC6J6Q8682F9WA
kind: convention
title: Pre-attach toasts go through client::startup_notice (in-process static, or CANDI_STARTUP_NOTICE env for child clients)
about:
- candi/src/client/startup_notice.rs
- candi/src/client/shell/endpoints.rs
- candi/src/remote/attach.rs
links: []
supersedes: []
by:
  agent: a12
  task: session-auto-upgrade
  branch: master
created: 2026-12-23T14:16:15Z
---

Queue with startup_notice::set(title, body) before run_client. The remote bridge passes env_value(title, body) on the child client command. The shell shows it once on the first snapshot (endpoints.rs show_startup_notice). In cfg(test) the queue is thread-local, because parallel tests all take it.

---
id: 01MAHE13JMP5EK0DVY65NKZNKE
kind: convention
title: 'Client session jump: ClientShellInput.session_switch -> client::session_switch -> launcher loops'
about:
- candi/src/client/session_switch.rs
- candi/src/server/autodetect.rs
- candi/src/remote/attach.rs
- candi/src/client/shell_runtime.rs
links: []
supersedes: []
by:
  agent: a6
  task: session-manager-menu
  branch: master
created: 2026-12-23T12:29:15Z
---

Setting outcome.session_switch detaches the client and records the name. The local launcher server::autodetect::auto_detect_launch loops: session::switch_to(name) (explicit session, socket env overrides removed) and attaches again, spawning the server if needed. Under --remote the client is a child process: run_remote sets CANDI_SESSION_SWITCH_FILE, the child writes the name there, and the parent reruns run_remote_session for that session on the same host. Reuse this for any future 'attach elsewhere' action.

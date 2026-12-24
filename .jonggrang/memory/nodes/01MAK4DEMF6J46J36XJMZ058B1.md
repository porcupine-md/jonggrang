---
id: 01MAK4DEMF6J46J36XJMZ058B1
kind: fact
title: candi::remote_session_list_json(target) lists a remote host's sessions with attach's SSH setup
about:
- candi/src/remote/attach.rs
- candi/src/lib.rs
- crates/jg-cli/src/remote.rs
links: []
supersedes: []
by:
  agent: a11
  task: attach-session-picker-2
  branch: master
created: 2026-12-24T04:19:42Z
---

Built on SavedSshSetup::connect + session_list_json (candi/src/remote/attach.rs). Errors when the host has no binary yet or it cannot list (old binary): callers fall back. Call candi::set_launch_prefix(["runtime"]) first so the remote runs `jonggrang runtime session list --json`. The JSON has only name/running/default, no counts.

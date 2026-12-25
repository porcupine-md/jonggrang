---
id: 01MAP2QPDJ16H08GKZTANTR47Z
kind: fact
title: 'candi flake sweep (Dec 2026): 16 loaded runs of cargo test --lib, one real flake found and fixed'
about:
- candi/src/**
links: []
supersedes: []
by:
  agent: a11
  task: candi-flake-sweep
  branch: master
created: 2026-12-25T07:48:04Z
---

Under a looping cargo build --release -p jg-cli, 8 runs had one failure: deferred_worktree_open_disconnect_keeps_other_clients_focus (git ENOENT from the PATH swap). After the fix, 8 more runs were green. ssh_agent was fixed earlier. The 1-second elapsed asserts in remote/attach.rs and client/endpoint/supervisor.rs held under this load.

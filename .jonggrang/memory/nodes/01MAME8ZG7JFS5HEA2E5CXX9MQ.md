---
id: 01MAME8ZG7JFS5HEA2E5CXX9MQ
kind: gotcha
title: '`attach --remote` is two processes: a launcher plus a `client` child; signals and cleanup must cross both'
about:
- candi/src/remote/attach.rs
- candi/src/client/**
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: attach-sigterm-restore
  branch: master
created: 2026-12-24T16:31:16Z
---

candi/src/remote/attach.rs run_client_process spawns `<exe> … client` with the bridge socket in env; the launcher owns the SshStdioBridge and ssh temp config. The child's cmdline does not name the session, so find it with `pgrep -P <launcher>`. Signals sent to the launcher are forwarded by remote::attach::launcher_signals only while the child runs.

---
id: 01MAHTEDTRAP9Y0KANCH8HS7D5
kind: gotcha
title: 'Debug builds: candi uses $XDG_CONFIG_HOME/candi-dev but jg-runtime looks in candi/, so debug `up` misses its server'
about:
- crates/jg-runtime/src/lib.rs
- candi/src/config/io.rs
- crates/jg-cli/src/e2e/sandbox.rs
- e2e/13-remote-attach.yaml
links: []
supersedes: []
by:
  agent: a11
  task: e2e-runner
  branch: master
created: 2026-12-23T16:06:14Z
---

candi/src/config/io.rs app_dir_name() is `candi-dev` under debug_assertions, but jg-runtime config_dir()/sessions_dir() always uses `candi`. With a debug jonggrang, `up` starts a server (socket under candi-dev) and then times out ('did not answer within 15s') polling candi/. Product bug, not fixed in e2e-runner. The e2e sandbox (local and the remote temp dir) symlinks config/candi -> candi-dev as a workaround. Drop that workaround once this is fixed.

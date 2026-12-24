---
id: 01MAGM9SPJYPVRMCARYGTS7YKT
kind: gotcha
title: candi gate filter `config` also runs app/remote tests that mutate CANDI_CONFIG_PATH/HOME; take test_config_env_lock
about:
- candi/src/config/**
- candi/src/remote/attach.rs
- candi/src/app/mod.rs
links: []
supersedes: []
by:
  agent: a11
  task: auto-compact
  branch: master
created: 2026-12-23T04:59:37Z
---

Any candi lib test that reads config_path(), HOME or XDG_* must hold crate::config::test_config_env_lock(), because app/mod.rs, session.rs and others set those env vars in parallel. config::io's config_diagnostic_summary_* tests now take it. remote::attach ssh-config tests still race on HOME, so the gate `cargo test --lib -- client::shell config api` fails about 1 in 3 runs.

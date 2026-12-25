---
id: 01MAPT97TF5ENPCBZ2PXDFRXRK
kind: decision
title: Teams share candi's `default` session; runtime::SHARED_SESSION and up_default decide the fallback
about:
- crates/jg-cli/src/runtime.rs
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/onboard/up.rs
links: []
supersedes: []
by:
  agent: a11
  task: up-default-session
  branch: master
created: 2026-12-25T14:39:36Z
---

up's precedence: --session / --new-session > $CANDI_SESSION > recorded session in runtime.json (alive OR runtime::session_exists, i.e. stopped with state saved) > runtime::up_default ("default", or default_session(root) when [session] per_project = true in candi's config.toml). `default` is candi's own default session: socket <config>/candi.sock, state <config>/session.json, not under sessions/. session_exists("default") checks those files. attach maps "default" to a plain candi attach (no name).

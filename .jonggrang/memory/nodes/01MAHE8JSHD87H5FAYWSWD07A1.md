---
id: 01MAHE8JSHD87H5FAYWSWD07A1
kind: decision
title: Harness launch files live in ~/.config/jonggrang/harness/<kind>/<bin-hash>/, never in the project
about:
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/setup.rs
links: []
supersedes: []
by:
  agent: a11
  task: harness-files-global
  branch: master
created: 2026-12-23T12:33:20Z
---

LaunchCtx.global (harness::global_dir(home, kind, bin)) holds files that only embed the binary path; LaunchCtx.dir (.jonggrang/launch/<kind>/) holds project-specific ones only. Use install::write (atomic, skip if unchanged). Tests must call harness::launch_in / orchestrate::agent_launch_with with a temp config home, and CLI integration tests set XDG_CONFIG_HOME under the temp project, so the real ~/.config is never touched.

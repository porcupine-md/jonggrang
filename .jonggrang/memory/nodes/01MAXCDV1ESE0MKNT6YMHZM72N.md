---
id: 01MAXCDV1ESE0MKNT6YMHZM72N
kind: convention
title: 'e2e_harness: ProjectLaunch harnesses may write only PROJECT_LAUNCH_FILES into the project'
about:
- crates/jg-cli/tests/e2e_harness.rs
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a52
  task: antigravity-e2e
  branch: master
created: 2026-12-28T03:52:08Z
---

crates/jg-cli/tests/e2e_harness.rs keeps the 'agent add writes no project files' check for every kind, except a Strategy::ProjectLaunch harness, which must write exactly PROJECT_LAUNCH_FILES (.agents/hooks.json, .agents/mcp_config.json) with user entries kept. A new ProjectLaunch harness with other files must extend that list per kind. Check the files before calling harness::launch_in in the test: it writes the same project files itself.

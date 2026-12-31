---
id: 01MB6F51RFXEQHNY8YWAT0KG6T
kind: convention
title: clean.rs tests fake the process list per root with fake_process_list(root, Some(list|None))
about:
- crates/jg-cli/src/clean.rs
links: []
supersedes: []
by:
  agent: a98
  task: ci-macos-clean-auto
  branch: master
created: 2026-12-31T16:32:56Z
---

builds_running checks FAKE_PROCESS_LIST keyed by project root (a Mutex, so the auto prune's background thread sees it). Use it for tests that must not depend on the machine's cargo/rustc (the test runner's own cargo); Some(None) = process list unavailable. Reset with fake_process_list(root, None).

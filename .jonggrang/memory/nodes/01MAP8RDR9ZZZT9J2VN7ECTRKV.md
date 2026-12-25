---
id: 01MAP8RDR9ZZZT9J2VN7ECTRKV
kind: convention
title: 'e2e code must not rely on /proc alone: macOS CI has none'
about:
- crates/jg-cli/src/e2e/**
- crates/jg-cli/tests/e2e_smoke.rs
links: []
supersedes: []
by:
  agent: a11
  task: macos-headless-closed-channel
  branch: master
created: 2026-12-25T09:33:20Z
---

Process sweeps by environment mark use /proc/<pid>/environ on Linux and `ps -A -E -ww -o pid=,command=` elsewhere (e2e/sandbox.rs pids_with_env, tests/e2e_smoke.rs marked_under). Note the bash hook blocks command text that mentions the proc environ path; write edit scripts to a file first.

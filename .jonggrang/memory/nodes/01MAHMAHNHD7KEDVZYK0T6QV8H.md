---
id: 01MAHMAHNHD7KEDVZYK0T6QV8H
kind: gotcha
title: 'Security reviewer allowlist: only `security packet|gate`, and git options that pick another repo are refused'
about:
- crates/jg-hook/src/review_guard.rs
links: []
supersedes: []
by:
  agent: a11
  task: security-reviewer
  branch: master
created: 2026-12-23T14:19:16Z
---

`security install` would let a reviewed commit replace the skill the gate runs, so it is never allowed under a claim. git -C, --git-dir and --work-tree could load a config committed by the task under review (core.pager/fsmonitor run programs), so they are refused like -c, --config-env and --output. Keep both rules when extending review_guard::check_bash.

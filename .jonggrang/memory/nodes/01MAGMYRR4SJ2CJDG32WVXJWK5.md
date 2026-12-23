---
id: 01MAGMYRR4SJ2CJDG32WVXJWK5
kind: decision
title: 'Bash guard: holder''s recorded touches excuse concurrent changes; explicit writes never do'
about:
- crates/jg-hook/src/decide.rs
- crates/jg-hook/src/bashwatch.rs
links: []
supersedes: []
by:
  agent: a6
  task: bashwatch-concurrent-blame
  branch: master
created: 2026-12-23T05:11:04Z
---

decide::bash_guard order for a changed path in another lease: writes_path (redirect/cp/mv/sed -i target) → violation; else holder touched it since pre_at-TOUCH_SLACK_MS (bashwatch touch log .jonggrang/bash/touched/<agent>.json, written by lease_guard and Bash capture) → skip silently; else no_local_writes(command) → lease.suspect reason "concurrent change"; else named → violation, unnamed → suspect "not named". New write paths into a lease must call bashwatch::record_touch or the holder's Bash neighbours get blamed.

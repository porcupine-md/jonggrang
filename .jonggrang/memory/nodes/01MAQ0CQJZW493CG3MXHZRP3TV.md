---
id: 01MAQ0CQJZW493CG3MXHZRP3TV
kind: gotcha
title: 'Onboarding Preferences rows: tests navigate by row count and snapshot the step'
about:
- crates/jg-cli/src/onboard/**
- crates/jg-cli/src/snapshots/onboard_*
links: []
supersedes: []
by:
  agent: a14
  task: notify-events
  branch: master
created: 2026-12-25T16:26:22Z
---

Adding a row needs one more 'v' in onboard_summary_diffs_and_write_applies and regenerated onboard_preferences_*.txt (UPDATE_SNAPSHOTS=1 cargo test -p jg-cli --bin jonggrang onboard_step_snapshots). tui.rs's local on_off is inverted: it names the state space switches to.

---
id: 01MAQ0CQJXGC5Q9B0B9NXEYDT0
kind: convention
title: To notify the user of a new event, emit a ledger event and map its kind in notify::from_event
about:
- crates/jg-cli/src/notify.rs
- crates/jg-cli/src/ci.rs
- crates/jg-cli/src/watchdog.rs
links: []
supersedes: []
by:
  agent: a14
  task: notify-events
  branch: master
created: 2026-12-25T16:26:22Z
---

notify.rs reads events from its own cursor (meta notify.cursor). Mapped kinds: task.review, task.rejected {rejected_by, reason}, ci.failed {workflow, branch, run}, agent.stuck {reason}. Keep log text and gate output out of event data: only one redacted line reaches the notification.

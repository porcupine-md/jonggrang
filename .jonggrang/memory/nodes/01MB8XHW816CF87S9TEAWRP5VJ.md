---
id: 01MB8XHW816CF87S9TEAWRP5VJ
kind: convention
title: 'candi host.notify: note_host_toast logs state.toast; client notifies that mirror it are skipped'
about:
- candi/src/server/headless/notifications.rs
- candi/src/server/headless.rs
links: []
supersedes: []
by:
  agent: a114
  task: t31
  branch: master
created: 2027-01-01T15:23:05Z
---

send_notify_to_foreground_client logs a toast notify only when notify_is_state_toast is false (compares flat `title: body`). Any new path that forwards state.toast to clients is then deduped automatically; agent toasts under Terminal/System delivery never set state.toast, so their notify is the one line.

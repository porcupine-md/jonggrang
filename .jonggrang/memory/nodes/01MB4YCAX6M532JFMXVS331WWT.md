---
id: 01MB4YCAX6M532JFMXVS331WWT
kind: gotcha
title: Client drops a Finished toast unless the projected pane is Done; server sends it before the Done snapshot
about:
- candi/src/client/shell/notification_policy.rs
- candi/src/server/headless/notifications.rs
links: []
supersedes: []
by:
  agent: a71
  task: osc7501-toasts
  branch: master
created: 2026-12-31T02:20:34Z
---

notification_policy::notification_validation treats Finished as Current only when the snapshot shows Done; Working/Blocked mean AwaitingSnapshot (1s grace). The server emits SemanticNotification before the snapshot, so any new prior state a Finished can come from must be AwaitingSnapshot or the toast vanishes.

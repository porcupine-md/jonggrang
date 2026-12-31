---
id: 01MB4YCAX7HK1JKGNVF52XHCF8
kind: fact
title: Attached client toasts come from forward_semantic_agent_transition, not AppState.toast
about:
- candi/src/server/headless/notifications.rs
- candi/src/app/actions.rs
links: []
supersedes: []
by:
  agent: a71
  task: osc7501-toasts
  branch: master
created: 2026-12-31T02:20:34Z
---

With delivery=candi the client shell renders ServerMessage::SemanticNotification titles built in server/headless/notifications.rs; AppState::agent_notification_delivery titles only feed the server-side toast. Change titles in both (program_status_toast_title_for_pane).

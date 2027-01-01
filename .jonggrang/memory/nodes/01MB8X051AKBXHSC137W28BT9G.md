---
id: 01MB8X051AKBXHSC137W28BT9G
kind: fact
title: 'candi toasts reach operators as host.notify {source: candi} via candi/src/server/host_events.rs'
about:
- candi/src/server/**
- crates/jg-mcp/src/operator_candi.rs
links: []
supersedes: []
by:
  agent: a114
  task: t31
  branch: master
created: 2027-01-01T15:13:24Z
---

The headless server appends to session::data_dir()/operator-confirm/events.jsonl when state.toast changes (note_host_toast each loop tick) and in send_notify_to_foreground_client for non-Sound toast kinds; host_log is None under cfg(test). The operator notify tool's host.notify carries source: notify.

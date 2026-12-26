---
id: 01MATACBP8CH2KGSWBCV82XDRF
kind: decision
title: Picker Browse/New run on the server; shown unless RecentState::Unavailable
about:
- candi/src/client/shell/project_picker.rs
- candi/src/client/shell/project_picker/**
links: []
supersedes: []
by:
  agent: a40
  task: picker-server-browse
  branch: master
created: 2026-12-26T23:18:39Z
---

ProjectPickerOverlay::can_browse() = recent != Unavailable (no jonggrang, old server, other endpoint). Requests go through picker.outbox -> take_due -> tick_project_picker (called from tick_jonggrang and after each Repaint key); answers are matched by FilesQuery seq in picker.pending, stale ones dropped. remote_client only decides that the client's HOME is not used to shorten paths.

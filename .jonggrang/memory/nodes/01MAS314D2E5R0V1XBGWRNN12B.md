---
id: 01MAS314D2E5R0V1XBGWRNN12B
kind: gotcha
title: 'Project picker: Browse/New project touch the client''s filesystem, Recent and workspace cwd are the server''s'
about:
- candi/src/client/shell/project_picker.rs
- docs/sessions.md
- docs/keybindings.md
links: []
supersedes: []
by:
  agent: a37
  task: project-picker
  branch: master
created: 2026-12-26T11:50:57Z
---

project_picker.rs reads dirs and creates folders/git init locally in the candi client, but Recent comes from `jonggrang --json projects` run via the endpoint and WorkspaceCreate cwd is resolved on the server. With a remote endpoint these differ. Documented in docs/sessions.md and docs/keybindings.md; picker-up may move browse/create to the server.

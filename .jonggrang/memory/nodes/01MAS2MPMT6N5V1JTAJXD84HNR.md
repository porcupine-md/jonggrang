---
id: 01MAS2MPMT6N5V1JTAJXD84HNR
kind: gotcha
title: Shell tests that expect a new workspace to be created at once must set new_workspace_picker = false
about:
- candi/src/client/shell/tests/**
links: []
supersedes: []
by:
  agent: a37
  task: project-picker
  branch: master
created: 2026-12-26T11:44:09Z
---

Default new_workspace_picker = true makes NewWorkspace open the picker (and send `--json projects`) instead of WorkspaceCreate/Rename. Four tests (agents_worktrees_notifications, workspace_navigation, keybindings_settings, mobile) now set it false.

---
id: 01MAS2MPMSDX28H2PXC3S9CEKE
kind: module
title: 'candi Open project picker: project_picker.rs; picker-up replaces only open_project_workspace_stub'
about:
- candi/src/client/shell/project_picker.rs
- candi/src/client/shell/project_picker/**
- candi/src/client/shell/overlay_input.rs
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a37
  task: project-picker
  branch: master
created: 2026-12-26T11:44:09Z
---

All new-workspace paths call ClientShellState::new_workspace (project_picker.rs): picker when config.new_workspace_picker, else new_empty_workspace (old behaviour incl. prompt_new_workspace_name). Picker returns PickerAction {OpenProject{path}, NewProject{path}, EmptyShell}; run_picker_action sends OpenProject/NewProject to open_project_workspace_stub (WorkspaceCreate cwd=path). NewProject's folder + git init are already created by the picker. Module is declared in overlay_input.rs via #[path] so its path is shell::overlay_input::project_picker. Recent = JonggrangPurpose::Projects, exec root "/", failures -> RecentState::Unavailable silently.

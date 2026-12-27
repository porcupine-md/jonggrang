---
id: 01MAV3EWG70SDFHC15CHYVC0JX
kind: decision
title: 'Projects folder: projects.dir, else projects.clone_dir, else ~/workspaces; shared by clone and New project'
about:
- crates/jg-cli/src/projects/**
- candi/src/client/shell/project_picker.rs
- candi/src/api/schema/jonggrang.rs
links: []
supersedes: []
by:
  agent: a45
  task: new-project-workspaces-2
  branch: master
created: 2026-12-27T06:36:56Z
---

clone.rs configured_dir/projects_dir resolve it; `projects dir` prints it; `projects new NAME` (no parent) creates in it and creates the folder when missing (also when a typed parent equals it). The picker sends no parent while the parent field is untouched (parent_edited=false), so the server picks/creates the folder.

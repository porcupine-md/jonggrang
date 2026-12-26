---
id: 01MATACBP74PPXT3733RMZYBH2
kind: convention
title: '`projects ls|new` JSON is a contract with candi''s picker (parse_ls/parse_new in project_picker.rs)'
about:
- crates/jg-cli/src/projects/**
- candi/src/client/shell/project_picker.rs
- candi/src/api/schema/jonggrang.rs
links: []
supersedes: []
by:
  agent: a40
  task: picker-server-browse
  branch: master
created: 2026-12-26T23:18:39Z
---

ls: {home, dir (canonical), entries:[{name,project,git}], truncated}, cap 200, hidden only if --prefix starts with '.'. new: {path, git}; refuses non-empty existing dir, reuses empty. candi sends `--json projects ls DIR [--prefix=P]` (the `=` form only) and `--json projects new PARENT NAME` with root '/'; allowlist server_path() wants '/…', '~' or '~/…'. Change shape, picker and docs/sessions.md together.

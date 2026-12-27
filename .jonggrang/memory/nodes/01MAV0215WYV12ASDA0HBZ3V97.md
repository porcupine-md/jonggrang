---
id: 01MAV0215WYV12ASDA0HBZ3V97
kind: convention
title: '`projects clone URL --dry-run --json` is the picker''s clone plan: {path,name,existing,url,clone_dir,host,dry_run}'
about:
- crates/jg-cli/src/projects/clone.rs
- candi/src/client/shell/project_picker.rs
- candi/src/api/schema/jonggrang.rs
links: []
supersedes: []
by:
  agent: a45
  task: picker-clone
  branch: master
created: 2026-12-27T05:37:29Z
---

candi's Clone from git… view sends it debounced (FilesQuery::ClonePlan) and parses it with parse_clone. It creates nothing (no mkdir). The allowlist takes only `--json projects clone URL [--dir D] --dry-run` with --dry-run last. Change the shape, parse_clone and docs/sessions.md together.

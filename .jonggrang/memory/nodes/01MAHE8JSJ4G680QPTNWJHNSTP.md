---
id: 01MAHE8JSJ4G680QPTNWJHNSTP
kind: convention
title: 'Every harness Spec has uninstall: removes only jonggrang-owned project files (header) or entries'
about:
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a11
  task: harness-files-global
  branch: master
created: 2026-12-23T12:33:20Z
---

harness::migrate (run by init and up via setup::migrate_project_files) calls Spec.uninstall for available launch-capable harnesses. Whole files go only when they start with our header (pi HEADER, opencode HEADER); from shared JSON/TOML only our entries are removed, and the file is deleted if empty. Changing a generated file's first line breaks migration matching. Stubs use `uninstall: |_| Ok(Vec::new())`.

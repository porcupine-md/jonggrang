---
id: 01MAHFB07K35HGKJAE3J39SMFB
kind: convention
title: 'Launch-only adapters: install() errors, installed() false, files in global or launch dir'
about:
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a6
  task: harness-adapters-a
  branch: master
created: 2026-12-23T12:52:08Z
---

Without Strategy::ProjectFiles, needs_project_files is false, so init never calls install. Return Error::Invalid("takes … at launch") from install. Files that depend only on the binary go in c.global; anything copying user config or secrets, or per-project, goes in c.dir (.jonggrang/launch/<kind>/).

---
id: 01MAS26PVQPZZ241QBKSKGNJ3G
kind: convention
title: '`jonggrang --json projects` output is a contract read by candi''s project picker'
about:
- crates/jg-cli/src/projects.rs
- docs/sessions.md
- candi/**
links: []
supersedes: []
by:
  agent: a36
  task: recent-projects
  branch: master
created: 2026-12-26T11:36:31Z
---

Shape: {"projects":[{path,name,last_used(unix secs),last_session,status:running|stopped,running,session,workspace}]}. session/workspace are non-null only while running. candi calls it via jonggrang.exec with `--root /` and expects it to work outside any project, printing {"projects":[]} when the file is missing. Change fields only together with candi's picker and docs/sessions.md "Recent projects".

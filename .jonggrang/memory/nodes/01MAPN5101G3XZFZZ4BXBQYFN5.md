---
id: 01MAPN5101G3XZFZZ4BXBQYFN5
kind: convention
title: '`--no-files` drops both file viewer tabs (files and changes)'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/wizard.rs
- e2e/**
links: []
supersedes: []
by:
  agent: a6
  task: changes-tab
  branch: master
created: 2026-12-25T13:09:55Z
---

Team::without_files and the wizard's --no-files drop TabKind::Changes too. e2e scenarios rely on `up --no-files --no-git` giving only the team tab. A new viewer tab kind must follow this, or extend the e2e expectations.

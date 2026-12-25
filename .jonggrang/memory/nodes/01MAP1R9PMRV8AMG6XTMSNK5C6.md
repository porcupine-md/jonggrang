---
id: 01MAP1R9PMRV8AMG6XTMSNK5C6
kind: gotcha
title: 'ClientShellOverlay sits at clippy''s large_enum_variant limit: box new fields in ClientConfirmCloseOverlay'
about:
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a6
  task: remote-security
  branch: master
created: 2026-12-25T07:30:55Z
---

Adding a plain Vec field to ClientConfirmCloseOverlay failed clippy -D warnings (408 vs 200 bytes). Put new data behind Option<Box<..>>, as jonggrang_confirm and clipboard_write do. Every struct literal of that overlay must list the new field: about 7 sites, including the tests close_tab.rs and graphics.rs.

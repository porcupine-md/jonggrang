---
id: 01MATZ77QW2JECNN5FCHAWB9N7
kind: convention
title: 'projects clone URL check lives twice: jg-cli clone::normalize and candi clone_url must stay in step'
about:
- candi/src/api/schema/jonggrang.rs
- crates/jg-cli/src/projects/clone.rs
links: []
supersedes: []
by:
  agent: a45
  task: projects-clone
  branch: master
created: 2026-12-27T05:22:51Z
---

candi/src/api/schema/jonggrang.rs clone_url mirrors crates/jg-cli/src/projects/clone.rs normalize (accepted forms, ext::/fd::, leading '-', ctrl chars, 2048 bytes). Change both together; the allowlist only takes `--json projects clone URL [--dir PATH]` in that order.

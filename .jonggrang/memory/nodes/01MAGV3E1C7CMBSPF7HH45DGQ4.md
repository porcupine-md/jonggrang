---
id: 01MAGV3E1C7CMBSPF7HH45DGQ4
kind: decision
title: 'Clones: branch verbatim, slug only for folder/workspace label, recorded in <git-common-dir>/jonggrang-clones.json'
about:
- crates/jg-cli/src/clone.rs
- crates/jg-cli/src/runtime.rs
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a11
  task: clone-branch-name
  branch: master
created: 2026-12-23T06:58:28Z
---

clone.rs: Clone.name is the slug (folder <repo>.clones/<slug>, workspace label <slug>, no longer <repo>:<name>); Clone.branch is what the user typed. clone_of/list detect clones by the record, then a legacy clone/* branch, then a folder directly in <repo>.clones/. close finds by branch first, then slug, and drops the record. Candi (client/shell/jonggrang.rs clone_target) cannot read the record and detects by a <x>.clones ancestor of the space cwd, or a legacy branch.

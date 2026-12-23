---
id: 01MAGV3E1ET03BRHXNVWV2Q0VR
kind: gotcha
title: rustfmt on crates/jg-cli/src/main.rs follows its mod tree and rewrites unrelated files
about:
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: a11
  task: clone-branch-name
  branch: master
created: 2026-12-23T06:58:28Z
---

Running `rustfmt main.rs` reformats remote.rs, skill.rs, task.rs and team.rs, which are not rustfmt-clean on master. Format only leaf files, or skip main.rs. To undo, restore each file with git show HEAD:<file> > <file> (only for files in your own lease).

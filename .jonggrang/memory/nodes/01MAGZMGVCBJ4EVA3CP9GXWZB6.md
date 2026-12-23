---
id: 01MAGZMGVCBJ4EVA3CP9GXWZB6
kind: convention
title: User-facing name is `jonggrang branch`; `clone` is only a hidden clap alias and internal identifier
about:
- crates/jg-cli/src/clone.rs
- crates/jg-cli/src/main.rs
- candi/src/client/shell/jonggrang.rs
- candi/src/client/shell/context_menu.rs
links: []
supersedes: []
by:
  agent: a11
  task: clone-to-branch
  branch: master
created: 2026-12-23T08:17:42Z
---

Say "branch" in help, messages, menus and docs. Internals (clone.rs, CloneArgs, Action::NewClone/CloseClone, <repo>.clones/ folder, jonggrang-clones.json, runtime.json "clone" key) intentionally keep the old name; don't rename the folder or record format.

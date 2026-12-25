---
id: 01MAPN50ZYBPZ943GRS1JZBP1B
kind: module
title: 'Changes view: jg-view changes.rs (git model) + changesview.rs (App mode 4); diff lives in App::dv'
about:
- crates/jg-view/src/changes.rs
- crates/jg-view/src/changesview.rs
- crates/jg-view/src/app.rs
- crates/jg-view/src/draw.rs
links: []
supersedes: []
by:
  agent: a6
  task: changes-tab
  branch: master
created: 2026-12-25T13:09:55Z
---

Task commits are read from git (Jonggrang-Task trailer, else a tN: subject), so jg-view needs no ledger. In Mode::Changes App::tick calls changes_tick and returns early; never let reload()/load_diff run there, or the file diff replaces the commit diff. Header: 1 Files, 2 Uncommitted (old Mode::Diffs), 3 Git, 4 Changes.

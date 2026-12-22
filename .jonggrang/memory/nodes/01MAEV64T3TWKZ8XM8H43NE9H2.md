---
id: 01MAEV64T3TWKZ8XM8H43NE9H2
kind: gotcha
title: pull --rebase --autostash exits 0 on stash conflicts
about:
- crates/jg-view/src/gitview.rs
- crates/jg-view/src/gittests.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: git-autostash
  branch: master
created: 2026-12-22T12:21:28Z
---

Git prints 'Applying autostash resulted in conflicts' and leaves UU files plus stash@{0}: autostash, but the command still exits 0. The Git view treats that as a note (Follow::Autostash), not a failed rebase. A dirty tree makes plain pull --rebase fail with 'cannot pull with rebase'; the confirm then runs --autostash.

---
id: 01MAGSZN5VH1GQDQR97PQN7SAN
kind: decision
title: A clone's team is a workspace <repo>:<name> in the parent's/caller's session, decided by runtime::up_place
about:
- crates/jg-cli/src/clone.rs
- crates/jg-cli/src/runtime.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: clone-into-workspace
  branch: master
created: 2026-12-23T06:38:56Z
---

up_place: clone's own recorded live session > $CANDI_SESSION > parent's recorded live session > default_session(parent repo). --session wins. A clone never claims a session of its own. up reuses the clone's recorded workspace while workspace.get answers. clone close closes only runtime.json's workspace (close_team); server.stop only for an emptied legacy <repo>-<name> session.

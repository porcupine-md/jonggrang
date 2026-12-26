---
id: 01MAT9FDBVEFQGGHKKCZKJNP3F
kind: gotcha
title: discover() takes SessionSrc lists so tests pass fake sockets; report() needs a Send+Sync+'static live fn
about:
- crates/jg-cli/src/projects.rs
- crates/jg-cli/src/projects/**
links: []
supersedes: []
by:
  agent: a40
  task: projects-backfill
  branch: master
created: 2026-12-26T23:02:51Z
---

Use discover::sessions_in(cfg) on a temp candi config dir, or build SessionSrc with a FakeCandi socket (it may live in /tmp because of sun_path limits). report(file, live) spawns a thread per entry, so closures passed must be 'static.

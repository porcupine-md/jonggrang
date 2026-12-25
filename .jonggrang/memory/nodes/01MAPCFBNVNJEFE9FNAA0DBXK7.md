---
id: 01MAPCFBNVNJEFE9FNAA0DBXK7
kind: convention
title: candi run_server logs any returned error at ERROR (event=server.failed) before app.shutdown
about:
- candi/src/server/headless/bootstrap.rs
links: []
supersedes: []
by:
  agent: a12
  task: macos-server-exits-on-create
  branch: master
created: 2026-12-25T10:38:17Z
---

The detached server's stderr is discarded, so a startup or loop error would otherwise leave only 'candi exiting outcome=completed' in candi-server.log. Look for server.failed first when a server dies silently.

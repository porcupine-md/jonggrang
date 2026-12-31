---
id: 01MB4QGQD7N6DZASBWSRD0010N
kind: convention
title: Panes get BROWSER=<socket dir>/browser-open (runs `jonggrang open`) and JONGGRANG_OPEN=1
about:
- candi/src/integration/env.rs
- crates/jg-cli/src/open.rs
links: []
supersedes: []
by:
  agent: a71
  task: jonggrang-open-2
  branch: master
created: 2026-12-31T00:20:38Z
---

Set in candi/src/integration/env.rs. A BROWSER set explicitly in candi's pane env config wins. open_locally removes BROWSER from the child's env to avoid loops.

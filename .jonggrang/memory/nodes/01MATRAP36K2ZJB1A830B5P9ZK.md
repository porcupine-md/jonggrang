---
id: 01MATRAP36K2ZJB1A830B5P9ZK
kind: gotcha
title: Keys go to a popup terminal before any overlay; the confirm overlay is checked first in input.rs route_key_press
about:
- candi/src/client/shell/input.rs
- candi/src/client/shell/mouse.rs
links: []
supersedes: []
by:
  agent: a42
  task: t16
  branch: master
created: 2026-12-27T03:22:24Z
---

popup_input_target() wins over self.overlay in route_key_press, and mouse.rs closes any overlay on a click outside its buttons. The confirm overlay is special-cased in both so it can neither be starved nor dismissed by a click; copy that if another overlay must never be bypassed.

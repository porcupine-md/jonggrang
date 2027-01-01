---
id: 01MB8MT5TG88P20FR9HADN8JM7
kind: gotcha
title: candi pane.set_size locks a terminal's size until pane close (or set_size without cols/rows)
about:
- candi/src/app/api/**
- candi/src/api/**
links: []
supersedes: []
by:
  agent: a102
  task: op-interactive-tty-5
  branch: master
created: 2027-01-01T12:50:20Z
---

It inserts the terminal into direct_attach_resize_locks; ui/panes.rs skips layout resizes for locked terminals. pane.send_text needs UTF-8, so raw bytes go through pane.write {data_b64} (runtime.try_send_bytes).

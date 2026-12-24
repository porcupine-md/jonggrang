---
id: 01MAK8A1JC54W4SG0CKT0YPJEV
kind: convention
title: 'e2e TUIs: drive them with pane.send_input/send_keys + `e2e screen`; outside candi use script and a fifo'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: e2e-v031
  branch: master
created: 2026-12-24T05:27:45Z
---

Steps: spawn the runtime server, workspace.create, pane.list (save P), pane.send_input {text, keys:["enter"]}, pane.send_keys {keys:["n"|"down"|"enter"]}, then wait: jonggrang e2e screen "$P". For attach (it needs its own tty), use `script -qfec CMD LOG < fifo` and write keys to the fifo (see 18-attach-picker).

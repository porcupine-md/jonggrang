---
id: 01MAK6F4P8Y8SVV1TZVKT357T8
kind: fact
title: Keybindings profile export keeps only the live part of multi-key defaults
about:
- candi/src/config/model.rs
links: []
supersedes: []
by:
  agent: a12
  task: tab-ctrl-arrows
  branch: master
created: 2026-12-24T04:55:35Z
---

config/model.rs effective_action_config: when a default has several bindings and some are displaced (by the user prefix or a command), the profile writes only the live labels, so a round trip doesn't revive the displaced ones.

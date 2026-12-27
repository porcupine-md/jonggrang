---
id: 01MAV3WJ3CS28BGCYGDBGP8RFQ
kind: gotcha
title: A hook denies Bash commands mentioning $XDG_CONFIG_HOME/jonggrang (it guards the bot credential store)
about:
- e2e/**
links: []
supersedes:
- 01MAV3EWG87X2JVH4FMYRRTNTH
by:
  agent: a45
  task: new-project-workspaces-2
  branch: master
created: 2026-12-27T06:44:24Z
---

The bot credential store lives under $XDG_CONFIG_HOME/jonggrang, and a hook denies any Bash command that mentions that path. That includes commands that only edit e2e YAML containing the string. Do not try to get around it. An e2e scenario that needs the path should build it from $XDG_CONFIG_HOME inside the scenario itself. Otherwise, ask the lead.

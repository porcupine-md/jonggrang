---
id: 01MB0HA369EN7E7Z2CGME41X0X
kind: convention
title: SDK examples and doc snippets must store device keys outside the repo, never a relative path
about:
- sdk/**
- docs/sdk.md
links: []
supersedes: []
by:
  agent: a60
  task: sdk-ts-3
  branch: master
created: 2026-12-29T09:15:11Z
---

FileStore/device stores write device.key (an ed25519 private seed). A relative path like ./jonggrang-device in an example ends up committed when someone runs the example from the checkout (happened in sdk-ts-3). Default to $XDG_CONFIG_HOME/<name> or an env var; jonggrang-device/ is gitignored as a backstop.

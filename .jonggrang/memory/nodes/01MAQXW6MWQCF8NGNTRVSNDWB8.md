---
id: 01MAQXW6MWQCF8NGNTRVSNDWB8
kind: gotcha
title: Bot pushes via HTTPS with the bot's credential helper, never the user's SSH key or login
about:
- crates/jg-cli/src/bot/pickup/**
links: []
supersedes: []
by:
  agent: a18
  task: bot-pickup
  branch: master
created: 2026-12-26T01:01:38Z
---

world.rs rewrites origin (git@/ssh://) to https://host/path and runs git with credential.helper cleared then set to the bot's gh/glab helper. Do not push for the bot with plain `git push origin`.

---
id: 01MAK06KG2RM61AZ59HDDY2KRV
kind: gotcha
title: '`update` is dispatched before project-root resolution in main.rs'
about:
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: a12
  task: self-update
  branch: master
created: 2026-12-24T03:06:04Z
---

Like `skill`, Cmd::Update returns early in dispatch() so it works outside any project; its match arm further down is unreachable!(). `jonggrang update --version vX` is safe from runtime::route's --version interception, which matches only when argv has exactly two words.

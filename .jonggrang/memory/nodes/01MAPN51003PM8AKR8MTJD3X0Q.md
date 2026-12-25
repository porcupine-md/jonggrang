---
id: 01MAPN51003PM8AKR8MTJD3X0Q
kind: gotcha
title: A new wizard question needs an extra Enter in every scripted feed, or the test loops forever
about:
- crates/jg-cli/src/wizard.rs
links: []
supersedes: []
by:
  agent: a6
  task: changes-tab
  branch: master
created: 2026-12-25T13:09:55Z
---

wizard::interactive re-asks on a plan error and EOF answers defaults, so a feed shifted by one question (for example a max_agents below the agent count) never ends: cargo test hangs instead of failing. Count the questions in interview() when you add one.

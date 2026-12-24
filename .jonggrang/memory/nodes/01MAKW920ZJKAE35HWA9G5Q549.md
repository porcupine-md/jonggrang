---
id: 01MAKW920ZJKAE35HWA9G5Q549
kind: gotcha
title: 'Wizard test fixtures need a tab with `board: right` and `tab:` on every agent'
about:
- crates/jg-cli/src/onboard/**/tests.rs
links: []
supersedes: []
by:
  agent: a11
  task: onboard-max-agents-nav-2
  branch: master
created: 2026-12-24T11:16:44Z
---

Team::parse rejects a team file with no tab holding the board, and an agent without `tab`. Copy the LEAD_ONLY / PROJECT_TEAM fixtures in onboard tests rather than writing a minimal YAML.

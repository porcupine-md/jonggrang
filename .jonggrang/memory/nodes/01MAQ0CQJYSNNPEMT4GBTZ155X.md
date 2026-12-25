---
id: 01MAQ0CQJYSNNPEMT4GBTZ155X
kind: gotcha
title: 'Team has deny_unknown_fields: a new top-level jonggrang.yaml block needs a Team field'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/notify.rs
links: []
supersedes: []
by:
  agent: a14
  task: notify-events
  branch: master
created: 2026-12-25T16:26:22Z
---

Otherwise the team file fails to parse. notify:, github:, watchdog: each have a field with skip_serializing_if = is_default. notify reads its own block with serde_yaml::Value so it can merge global and project field by field.

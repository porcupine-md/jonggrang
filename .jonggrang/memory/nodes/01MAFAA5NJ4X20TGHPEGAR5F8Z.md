---
id: 01MAFAA5NJ4X20TGHPEGAR5F8Z
kind: gotcha
title: Team.reuse_gone defaults true and is skipped when true; set it in Team literals
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/globalsetup.rs
links: []
supersedes: []
by:
  agent: a6
  task: t13
  branch: master
created: 2026-12-22T16:45:49Z
---

#[serde(default = "yes", skip_serializing_if = "is_yes")] keeps existing YAML/up --json unchanged. globalsetup Answers carries it (from_team/to_team) and --no-reuse-gone turns it off; there is no interview question for it.

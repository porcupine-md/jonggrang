---
id: 01MAQ0JKKWCN0FBX1WH63R2ZMX
kind: gotcha
title: 'Team::parse validates tabs and agents: a jonggrang.yaml with only a feature block fails to load'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/ci.rs
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: ci-react
  branch: master
created: 2026-12-25T16:29:35Z
---

Team::parse/load_or_default errors with 'tabs: at least one tab is needed' or 'agents: ...' for partial files. Feature config that must work on its own (see ci::Config::from_yaml) should read just its key from Team::active_path. In tests, build a full team as serde_yaml::to_string(&Team::default_team()) + your block.

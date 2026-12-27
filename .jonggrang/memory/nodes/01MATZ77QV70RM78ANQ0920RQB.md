---
id: 01MATZ77QV70RM78ANQ0920RQB
kind: gotcha
title: 'Team has deny_unknown_fields: a new global-file key (e.g. projects.clone_dir) needs a Team field too'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/projects/**
links: []
supersedes: []
by:
  agent: a45
  task: projects-clone
  branch: master
created: 2026-12-27T05:22:51Z
---

Settings read from ~/.config/jonggrang/jonggrang.yaml outside team.rs must still be declared on team::Team, or `up` refuses the file. projects.clone_dir is a ProjectsConfig field; clone.rs reads it leniently via serde_yaml::Value so an otherwise-invalid team file doesn't break cloning.

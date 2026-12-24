---
id: 01MAN4C933YV7CSVEQ1NDEN4EN
kind: decision
title: jonggrang branch passes up a --config inherited from the parent; it writes no example jonggrang.yaml
about:
- crates/jg-cli/src/clone.rs
- docs/branches.md
links: []
supersedes:
- 01MAN3VK5MP0W9NYPWTBG4Z34J
by:
  agent: a11
  task: branch-config-question
  branch: master
created: 2026-12-24T22:57:33Z
---

clone::inherited_config: parent runtime.json team_config, else parent jonggrang.yaml (worktree copy -> 'project', else parent path), else 'global', else none. An explicit --config wins. This keeps `up` from asking project-vs-global in a branch.

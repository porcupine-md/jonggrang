---
id: 01MAQ4AYYSPF3FB9K13EAPM34H
kind: gotcha
title: Adding a viewer header tab or a default team tab changes many snapshots and tab-list tests
about:
- crates/jg-view/src/app.rs
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/wizard.rs
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: issues-tab
  branch: master
created: 2026-12-25T17:35:19Z
---

The header line is in every jg-view snapshot (UPDATE_SNAPSHOTS=1 cargo test -p jg-view, then check the diff is header-only). A new default tab also changes the up wizard summary snapshots (line count), tests/team.rs, tests/changes_tab.rs, wizard tests, team.rs default-tab test and e2e/19-layout-reset exact `tabs:` lists.

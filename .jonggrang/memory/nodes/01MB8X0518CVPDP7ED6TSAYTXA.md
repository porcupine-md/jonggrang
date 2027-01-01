---
id: 01MB8X0518CVPDP7ED6TSAYTXA
kind: gotcha
title: 'SDK Operator::events adds the handle''s project to a filter naming none: other projects'' events are dropped'
about:
- crates/jonggrang-sdk/**
- e2e/50-native-client-api.yaml
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a114
  task: t31
  branch: master
created: 2027-01-01T15:13:24Z
---

jonggrang-sdk default_project() fills EventFilter.project with the handle's project when the filter names no project. To watch project.opened/closed (or any event) of another project, set EventFilter.projects explicitly. In e2e the native example's `push … --project A --project B` does that; two projects also keep the watch on the operator's own session instead of the single project's session (which may stop).

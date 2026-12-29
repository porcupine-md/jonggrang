---
id: 01MB0GRDBE2W5C0AT7CC7FK685
kind: decision
title: Rust per-tool methods live under Operator::api() (Call builder, IntoFuture), not directly on Operator
about:
- crates/jonggrang-sdk/src/**
links: []
supersedes: []
by:
  agent: a61
  task: sdk-full-api
  branch: master
created: 2026-12-29T09:05:32Z
---

Direct names would clash with the pre-existing hand-written methods (team_status, task_add, pane_read, diff…) whose signatures must stay. op.api().tool(required).opt(x).await; op.run(<Tool>Args) for structs; with_project fills `project` only for tools where it is optional.

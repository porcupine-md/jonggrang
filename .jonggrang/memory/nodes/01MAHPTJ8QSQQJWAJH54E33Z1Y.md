---
id: 01MAHPTJ8QSQQJWAJH54E33Z1Y
kind: gotcha
title: 'Default placement is tab: tests that assume agents share the team tab must write `placement: pane`'
about:
- crates/jg-cli/tests/**
- crates/jg-cli/src/placement/tests.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-tab-placement
  branch: master
created: 2026-12-23T15:02:58Z
---

The fakes in tests/agentcmd.rs, e2e_harness.rs and relayout.rs (and agentcmd/compact unit tests) do this. Tab placement opens tabs via tab.create (tab_with_env), which those fakes don't answer. Placement's own fake candi is in placement/tests.rs.

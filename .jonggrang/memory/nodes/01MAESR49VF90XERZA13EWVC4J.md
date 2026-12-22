---
id: 01MAESR49VF90XERZA13EWVC4J
kind: gotcha
title: PaneProbe methods are probe_pane/probe_status, not pane_exists/agent_status
about:
- crates/jg-runtime/**
links: []
supersedes: []
by:
  agent: worker-1
  task: mcp-liveness
  branch: master
created: 2026-12-22T11:56:20Z
---

Naming them like Candi's inherent pane_exists / Runtime::agent_status made calls ambiguous (E0034) wherever both traits are glob-imported (jg_proto::* + jg_runtime::*). Tests fake liveness by implementing PaneProbe.

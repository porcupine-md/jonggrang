---
id: 01MAHPTJ8SDQQ603ZQ7B4N1Y8Y
kind: gotcha
title: 'Unit tests inherit JG_AGENT from the agent shell: call placement::place_as_lead, not place'
about:
- crates/jg-cli/src/placement.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-tab-placement
  branch: master
created: 2026-12-23T15:02:58Z
---

place() checks the caller is the lead via pane::Caller::from_env; under cargo test from a worker pane that resolves to the worker and refuses.

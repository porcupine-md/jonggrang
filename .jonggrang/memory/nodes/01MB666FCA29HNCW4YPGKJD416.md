---
id: 01MB666FCA29HNCW4YPGKJD416
kind: gotcha
title: Event data carries data.delta (big JSON); human renderers must skip jg_core::delta::KEY
about:
- crates/jg-cli/src/**
- crates/jg-mcp/src/**
links: []
supersedes: []
by:
  agent: a88
  task: op-events-push
  branch: master
created: 2026-12-31T13:56:25Z
---

task./review./agent./lease. events get data.delta from jg_core::delta. Any code that prints every key of event data for people (board::event_detail) must filter jg_core::delta::KEY or lines end with a JSON blob. Readers that index specific keys are fine.

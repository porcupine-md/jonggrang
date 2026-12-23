---
id: 01MAGPHDQH618DMXV7SAXKXCZF
kind: gotcha
title: 'jg-mcp tests dispatch every listed tool with {}: binary-spawning tools must not spawn under cfg(test)'
about:
- crates/jg-mcp/src/**
links: []
supersedes: []
by:
  agent: a11
  task: lead-candi-control
  branch: master
created: 2026-12-23T05:38:44Z
---

tests.rs tools/list test calls each tool as a worker; a tool without required args (pane_list) would spawn the real jonggrang (reaching a live candi) or race tests_agent's process-global JONGGRANG_BIN. tools_pane has a #[cfg(test)] run_as that returns the argv. Test argv building as a pure function.

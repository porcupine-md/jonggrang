---
id: 01MAF4W3RF9F0YB6CT7JAPK04Z
kind: gotcha
title: 'JONGGRANG_BIN is process-global: keep all binary-calling jg-mcp tests in tests_agent''s single test'
about:
- crates/jg-mcp/src/tests_agent.rs
- crates/jg-mcp/src/tests.rs
links: []
supersedes: []
by:
  agent: a1
  task: mcp-agent-tools
  branch: master
created: 2026-12-22T15:10:45Z
---

lead_tools_are_lead_only_and_call_the_binary sets JONGGRANG_BIN to a recording script and checks the exact argv lines. A second test that sets it would race under the parallel test runner. Add checks to that test instead.

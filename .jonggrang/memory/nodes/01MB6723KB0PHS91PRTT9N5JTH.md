---
id: 01MB6723KB0PHS91PRTT9N5JTH
kind: gotcha
title: 'Host events in tests: an allowlisted operator sees only host lines whose scope.projects includes its project'
about:
- crates/jg-mcp/src/tests_operator*.rs
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a93
  task: t27
  branch: master
created: 2026-12-31T14:11:31Z
---

host_visible() hides unscoped or empty-scope host log lines from operators with a project allowlist. In tests with cfg.projects set, host_emit lines need scope {projects: [root]} or they disappear from events_wait/events_history.

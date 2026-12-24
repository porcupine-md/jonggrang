---
id: 01MAHFVPQ1HTWA4ZDT9PR9WGQ2
kind: convention
title: New jonggrang.exec commands need an allowlist entry with value checks in api/schema/jonggrang.rs
about:
- candi/src/api/schema/jonggrang.rs
links: []
supersedes: []
by:
  agent: a7
  task: candi-team-settings-2
  branch: master
created: 2026-12-23T13:01:15Z
---

team set flags are validated one by one (agent_spec, profile_name, number, layout/board words); agent add takes --spec SPEC or --profile NAME for worker|reviewer. Tests assert both the accepted argv the client builds and rejected variants.

---
id: 01MAPX3A807XS23MWYZC7HMG2G
kind: convention
title: Team names come from workspace labels `jonggrang:<name>`, in candi and jg-cli alike
about:
- candi/src/app/api/session_jobs.rs
- candi/src/client/shell/**
- crates/jg-cli/src/onboard/up.rs
links: []
supersedes: []
by:
  agent: a11
  task: shared-session-labels
  branch: master
created: 2026-12-25T15:28:48Z
---

candi session_jobs::team_names (SessionEntryInfo.teams) and jg-cli onboard::up::gather_sessions (the attach picker) both strip the `jonggrang:` prefix from workspace labels. Change both together if the label format changes. The agents sidebar's space_header uses the same rule.

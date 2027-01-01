---
id: 01MB8BS2VQ5RS12PJQP48PS8XP
kind: convention
title: Don't hard-code counts (e.g. operator tool count) in docs/img SVGs
about:
- docs/img/**
links: []
supersedes: []
by:
  agent: a111
  task: svg-stale-status-text
  branch: master
created: 2027-01-01T10:12:27Z
---

system-overview.svg said '53 tools' and went stale. Describe counts without a number ('API tools'); the live count is in docs/api/jonggrang-api.json.

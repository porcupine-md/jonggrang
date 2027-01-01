---
id: 01MB7F542HSV0FH5RQFQAG55AC
kind: gotcha
title: JSON from peer list/link list/operator tools has sorted keys; new fields break ordered e2e regexes
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a99
  task: peer-full-e2e-docs-2
  branch: master
created: 2027-01-01T01:52:12Z
---

peer list --json and the operator's pretty JSON print keys alphabetically (e.g. received, received_agents, received_projects; expired before peer before queued). Adding a field (received_agents) broke peers-iroh's '"received":"control","received_projects"'. Write regexes in alphabetical key order and allow optional new fields, or read one key per check.

---
id: 01MB8SSBM7WNB2H64NV2RTSHQM
kind: gotcha
title: 'e2e agent-conversation: team_status needs_input now carries "pending": null between options_source and target'
about:
- e2e/52-agent-conversation.yaml
links: []
supersedes: []
by:
  agent: a114
  task: interrupt-state-idle
  branch: master
created: 2027-01-01T14:17:16Z
---

Regexes over team_status needs_input must allow the pending key (it was added by api-followups); step 16 uses (?:"pending": null,\s*)?.

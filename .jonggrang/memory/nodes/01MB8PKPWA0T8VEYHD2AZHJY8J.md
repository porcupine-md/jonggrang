---
id: 01MB8PKPWA0T8VEYHD2AZHJY8J
kind: gotcha
title: 'stdio operator replies arrive out of order: sort by JSON-RPC id in e2e checks'
about:
- e2e/50-native-client-api.yaml
- e2e/stdio_operator.py
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-session-tools-project
  branch: master
created: 2027-01-01T13:21:45Z
---

jonggrang mcp --operator answers tools/call concurrently, so a piped batch of calls can reply 4 before 3. E2e steps that regex-match several replies in order must collect and sort them by id first (see native-client-api stale-session step). Likewise an events_wait used as a 'still pending' probe needs a narrow kinds filter, or any project event (agent status, operator.call) ends it early.

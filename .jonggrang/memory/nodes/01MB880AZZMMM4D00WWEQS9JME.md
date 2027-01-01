---
id: 01MB880AZZMMM4D00WWEQS9JME
kind: gotcha
title: Bash identity guard blocks any shell command text containing 'unset JG_ROOT' + jonggrang, even a python edit script
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a102
  task: op-panes-cross-session
  branch: master
created: 2027-01-01T09:06:30Z
---

Edit e2e yaml that runs a second project (unset JG_ROOT; jonggrang up) with the Edit tool, not via Bash heredocs/python. Running `jonggrang e2e run` itself is fine.

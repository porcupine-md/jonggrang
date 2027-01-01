---
id: 01MB7YNKGBTKCQK23HZ1315PTJ
kind: gotcha
title: Bash guard denies any command or script mentioning credential file names (.credentials.json, keychain entry)
about:
- crates/jg-mcp/src/operator_spec.rs
- crates/jg-mcp/src/operator_agents.rs
links: []
supersedes: []
by:
  agent: a102
  task: desktop-api-expose
  branch: master
created: 2027-01-01T06:23:21Z
---

Even a python edit script in the scratchpad is blocked if it contains such strings. Edit those doc/code strings with the Edit/Write tools instead; never obfuscate to dodge the hook.

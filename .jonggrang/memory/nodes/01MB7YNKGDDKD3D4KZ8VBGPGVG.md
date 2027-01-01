---
id: 01MB7YNKGDDKD3D4KZ8VBGPGVG
kind: convention
title: 'FEATURES api text: words with ''_'' must be real tool names'
about:
- crates/jg-mcp/src/operator_spec.rs
links: []
supersedes: []
by:
  agent: a102
  task: desktop-api-expose
  branch: master
created: 2027-01-01T06:23:21Z
---

feature_table_names_real_tools fails on any underscore word that is not a tool (e.g. state_since); describe fields in plain words there.

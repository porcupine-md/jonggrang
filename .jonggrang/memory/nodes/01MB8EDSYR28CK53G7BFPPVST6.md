---
id: 01MB8EDSYR28CK53G7BFPPVST6
kind: gotcha
title: 'FEATURES api column: any word with ''_'' must be a real tool name'
about:
- crates/jg-mcp/src/operator_spec.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-last-tool
  branch: master
created: 2027-01-01T10:58:43Z
---

operator_spec feature_table_names_real_tools fails on field names like last_tool in the api column; describe fields in words instead.

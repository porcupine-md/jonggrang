---
id: 01MB9SAKY0F56EDSVAHSRMR610
kind: gotcha
title: 'FEATURES api column: any word with ''_'' must be a real tool name'
about:
- crates/jg-mcp/src/operator_spec.rs
links: []
supersedes: []
by:
  agent: a118
  task: operator-startup-reason
  branch: master
created: 2027-01-01T23:28:27Z
---

operator_spec::tests::feature_table_names_real_tools splits the api column on , ; ( ) space and fails on any underscore word that is not a tool (e.g. a JSON key like jonggrang_error). Describe keys in words; that test is in jg-mcp, not in `cargo test -p jg-cli mcp`.

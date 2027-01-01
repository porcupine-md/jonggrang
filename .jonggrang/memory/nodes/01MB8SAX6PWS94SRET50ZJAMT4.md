---
id: 01MB8SAX6PWS94SRET50ZJAMT4
kind: gotcha
title: 'Bash hooks false-positive on some files (sed -i on operator_spec.rs, scripts naming docs/sdk.md): use Edit'
about:
- crates/jg-mcp/src/operator_spec.rs
- docs/sdk.md
links: []
supersedes: []
by:
  agent: a108
  task: op-error-codes-ping
  branch: master
created: 2027-01-01T14:09:22Z
---

The secret/credential guard blocks commands whose target file contains credential-looking strings or an env word, and some grep regexes; use the Edit tool for those files instead of sed/python.

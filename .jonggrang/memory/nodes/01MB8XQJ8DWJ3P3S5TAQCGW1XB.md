---
id: 01MB8XQJ8DWJ3P3S5TAQCGW1XB
kind: fact
title: FEATURES docs column accepts a page#anchor; api.md renders it verbatim as the link text and target
about:
- crates/jg-mcp/src/operator_spec.rs
links: []
supersedes: []
by:
  agent: a102
  task: features-machine-install
  branch: master
created: 2027-01-01T15:26:11Z
---

No test parses the docs column as a filename, and .jonggrang/check-doc-links.py strips anchors, so 'remote.md#section' works for deep links.

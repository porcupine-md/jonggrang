---
id: 01MB7WNRWQ6NAJ54F5HWCYVZVQ
kind: decision
title: Cross-project `link send --root B` labels the sender `name@<own project>`, resolved in the caller's ledger
about:
- crates/jg-cli/src/link.rs
- docs/commands.md
links: []
supersedes: []
by:
  agent: a103
  task: link-lead-cross-project
  branch: master
created: 2027-01-01T05:48:29Z
---

link::outside_label compares canonical target root with the caller's home (project::resolve_root(None) = $JG_ROOT else cwd project). Different + home initialised → sender `name@<project_name(home)>`, self check skipped; names containing '@' refused. Same project keeps 'cannot send a message to yourself'. Test store_send(p, home, …) directly rather than through env vars.

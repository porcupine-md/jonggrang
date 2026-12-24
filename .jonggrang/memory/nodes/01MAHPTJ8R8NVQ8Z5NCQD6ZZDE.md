---
id: 01MAHPTJ8R8NVQ8Z5NCQD6ZZDE
kind: convention
title: New `team set` flags must also be added to candi's jonggrang_exec_allowed allowlist
about:
- candi/src/api/schema/jonggrang.rs
- crates/jg-cli/src/wizard.rs
- candi/src/client/shell/settings/team.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-tab-placement
  branch: master
created: 2026-12-23T15:02:58Z
---

candi/src/api/schema/jonggrang.rs validates each team set flag/value; Settings → Team saves fail with 'the server accepts it' otherwise. Wizard interview gained a final placement question, so scripted feed() inputs need one more Enter.

---
id: 01MARPXAREPEP3SP3DCM2SZ4WK
kind: gotcha
title: Changing the jonggrang.yaml template comments in team.rs breaks the up_summary_* snapshots
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/snapshots/**
links: []
supersedes: []
by:
  agent: a34
  task: fresh-reuses-slot
  branch: master
created: 2026-12-26T08:19:09Z
---

up_wizard_snapshots prints the template's line count (@@ -0,0 +1,N @@). Lease crates/jg-cli/src/snapshots/up_summary_*.txt and run UPDATE_SNAPSHOTS=1 cargo test -p jg-cli --bin jonggrang up_wizard_snapshots.

---
id: 01MB4VZTK93H8XFAV3E62NNPZ4
kind: gotcha
title: Editing EXAMPLE_TEMPLATE in team.rs breaks the up_summary_{80,120} snapshots (hunk line count)
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/snapshots/**
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a71
  task: ci-up-snapshot
  branch: master
created: 2026-12-31T01:38:47Z
---

The up wizard summary renders `@@ -0,0 +1,N @@` for the jonggrang.yaml template, so any added or removed template line changes crates/jg-cli/src/snapshots/up_summary_*.txt. Whoever edits the template must run `UPDATE_SNAPSHOTS=1 cargo test -p jg-cli up_wizard_snapshots` and commit the snapshots too (lease crates/jg-cli/src/snapshots/**), or CI on main goes red.

---
id: 01MAQ0D3FCXPA40T988W3ZF5EA
kind: gotcha
title: Template lines added to team.rs change the up_summary_* snapshots' line count
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/snapshots/**
links: []
supersedes: []
by:
  agent: a7
  task: gate-isolate
  branch: master
created: 2026-12-25T16:26:34Z
---

onboard::up::tests::up_wizard_snapshots diffs the generated jonggrang.yaml (`@@ -0,0 +1,N @@`). Any new commented block in the team.rs template needs UPDATE_SNAPSHOTS=1 cargo test -p jg-cli up_wizard_snapshots, committed with the team.rs change.

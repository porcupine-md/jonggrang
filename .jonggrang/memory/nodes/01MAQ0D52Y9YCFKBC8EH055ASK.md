---
id: 01MAQ0D52Y9YCFKBC8EH055ASK
kind: gotcha
title: Editing the team.rs commented template changes the up wizard snapshots
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/snapshots/**
links: []
supersedes: []
by:
  agent: a13
  task: github-issue-import
  branch: master
created: 2026-12-25T16:26:36Z
---

The template line count appears in crates/jg-cli/src/snapshots/up_summary_{80,120}.txt. Regenerate with UPDATE_SNAPSHOTS=1 cargo test -p jg-cli up_wizard_snapshots, and lease_extend those files so they go into your commit.

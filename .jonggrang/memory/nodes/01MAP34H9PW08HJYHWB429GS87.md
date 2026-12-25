---
id: 01MAP34H9PW08HJYHWB429GS87
kind: gotcha
title: Adding a key or comment to the team-file EXAMPLE changes up_summary_80/120 snapshots (diff line count)
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/snapshots/**
links: []
supersedes: []
by:
  agent: a12
  task: session-summary
  branch: master
created: 2026-12-25T07:55:05Z
---

The onboarding wizard snapshot embeds the example team file's diff header (@@ -0,0 +1,N @@). Any added line in team.rs EXAMPLE text needs those two snapshots regenerated: lease them, reset to HEAD, then UPDATE_SNAPSHOTS=1 in a command naming both paths.

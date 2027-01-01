---
id: 01MB80S1ZT0A7809CQYWMFWHXJ
kind: gotcha
title: Changing the jonggrang.yaml template breaks the up_summary_80/120 snapshots (the diff hunk's line count)
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/snapshots/**
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a102
  task: release-0-50-0-3
  branch: master
created: 2027-01-01T07:00:11Z
---

crates/jg-cli/src/snapshots/up_summary_{80,120}.txt show '@@ -0,0 +1,N @@' for the generated jonggrang.yaml. Any task that adds or removes template lines must update N in both (or run with UPDATE_SNAPSHOTS=1), or cargo test --workspace fails. c9c7adca forgot this, and the 0.50.0 release fixed it.

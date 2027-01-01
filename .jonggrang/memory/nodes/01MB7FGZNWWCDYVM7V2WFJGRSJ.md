---
id: 01MB7FGZNWWCDYVM7V2WFJGRSJ
kind: gotcha
title: vPREV tag may include fixes landed after the release commit, missing from that version's CHANGELOG
about:
- CHANGELOG.md
- docs/release.md
links: []
supersedes: []
by:
  agent: a99
  task: release-0-49-0
  branch: master
created: 2027-01-01T01:58:41Z
---

v0.48.0 was tagged at 4a5dd289 (after the release commit 9f163b57), so the macOS clean fix and flaky-test fix were shipped but undocumented. When writing notes, compare `git log -1 vPREV` to the previous release commit and cover the gap, marked as already in the tag.

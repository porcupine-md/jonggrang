---
id: 01MAHPTJ8P58CSS57R3SK96RDX
kind: gotcha
title: candi tab.move insert_index is relative to the list before removal; moving right lands at index-1
about:
- crates/jg-cli/src/placement.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-tab-placement
  branch: master
created: 2026-12-23T15:02:58Z
---

placement::sort_tabs does a selection sort, re-listing tabs each step and always moving left (source > k), so the index is exact.

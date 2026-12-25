---
id: 01MAPK2G44786SA53NXYZWKV2M
kind: gotcha
title: 'Diff gutters are at least 3 digits wide (DiffDoc.numw >= 3): unified code starts at column 2*numw+6'
about:
- crates/jg-view/src/diffview.rs
- crates/jg-view/src/review.rs
links: []
supersedes: []
by:
  agent: a6
  task: diff-review-to-lead
  branch: master
created: 2026-12-25T12:33:35Z
---

Mouse-to-text mapping in review.rs (code_x) relies on render_row's gutter layout: unified ' o n ' + ' s ', split ' n ' + 's ' per side, the new side starting at (w-1)/2+1. Change both together.

---
id: 01MAGV3E1DSP321NXMT4RECYY5
kind: gotcha
title: git check-ref-format --branch accepts '@' and expands '@{-1}'; compare its output to the input
about:
- crates/jg-cli/src/clone.rs
links: []
supersedes: []
by:
  agent: a11
  task: clone-branch-name
  branch: master
created: 2026-12-23T06:58:28Z
---

`git check-ref-format --branch @` prints '@' and exits 0, and refs/heads/@ is a legal ref, but '@' means HEAD in git commands. clone::check_branch refuses '@', 'HEAD' and a leading '-', and requires the output to equal the input.

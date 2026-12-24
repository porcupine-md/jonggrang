---
id: 01MAK6F4P7HNAB3D5NZDJ18WR0
kind: gotcha
title: A default key binding that consumes input must be counted as owned by input_conformance, or the ratchet fails
about:
- candi/src/client/shell/tests/input_conformance.rs
links: []
supersedes: []
by:
  agent: a12
  task: tab-ctrl-arrows
  branch: master
created: 2026-12-24T04:55:35Z
---

keyboard_transparency_conformance counts keys Candi keeps as owned only when the outcome has a non-endpoint action, a mode change or an overlay. Endpoint requests are otherwise ignored, so TabFocus is now listed as owned. A new direct binding that sends another endpoint method needs the same treatment in absorb().

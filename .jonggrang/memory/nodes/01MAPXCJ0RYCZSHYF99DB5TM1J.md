---
id: 01MAPXCJ0RYCZSHYF99DB5TM1J
kind: gotcha
title: Changing which mouse events reach apps trips input_conformance::mouse_transparency_conformance (ratchet baseline 96)
about:
- candi/src/client/shell/mouse.rs
- candi/src/client/shell/tests/input_conformance.rs
links: []
supersedes: []
by:
  agent: a12
  task: quote-mouse-agent-panes
  branch: master
created: 2026-12-25T15:33:51Z
---

The matrix sends plain/shift/alt/ctrl gestures to mouse-reporting panes and counts any difference as a failure. Gestures that candi owns on purpose must be counted as candi_owned in run_mouse_conformance (as is done for shift+left), not by raising MOUSE_FAILURES_BASELINE.

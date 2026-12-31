---
id: 01MB5JDBT11946B0FHGWZJSCDK
kind: gotcha
title: Draw connector lines after the boxes they enter, or a box's white fill hides the arrowhead
about:
- docs/img/**
links: []
supersedes: []
by:
  agent: a81
  task: peers-illustrations
  branch: master
created: 2026-12-31T08:10:39Z
---

In SVG, later elements paint over earlier ones. A path drawn before a container rect with fill #fff disappears where it overlaps, arrowhead included.

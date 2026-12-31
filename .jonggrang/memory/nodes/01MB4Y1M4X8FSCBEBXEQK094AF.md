---
id: 01MB4Y1M4X8FSCBEBXEQK094AF
kind: gotcha
title: candi's full `cargo test --lib` flakes under load (remote_bridge, remote::process, unix_image_files)
about:
- candi/**
links: []
supersedes: []
by:
  agent: a72
  task: osc7501-done-badge
  branch: master
created: 2026-12-31T02:14:43Z
---

With several agents building at once, about 10 process and bridge tests failed in one gate run but passed when rerun on their own. Rerun the failing ones before assuming a regression.

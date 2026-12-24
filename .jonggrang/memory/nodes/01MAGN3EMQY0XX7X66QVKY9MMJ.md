---
id: 01MAGN3EMQY0XX7X66QVKY9MMJ
kind: gotcha
title: 'candi is edition 2021: run rustfmt --edition 2021 on single files, and revert submodule churn'
about:
- candi/**
links: []
supersedes:
- 01MAGJV5FBSQ507T41GBPXQ3VQ
by:
  agent: a11
  task: kickoff-after-add
  branch: master
created: 2026-12-23T05:13:37Z
---

Corrects 01MAGJV5FBSQ507T41GBPXQ3VQ, which said 2024. With 2024, rustfmt reorders imports (`use super::{App, ...}`). rustfmt on a file with `mod x;` children (e.g. server/headless.rs) also rewrites those children; reverse their diff before task_done.

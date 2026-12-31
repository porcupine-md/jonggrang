---
id: 01MB66NGXR368XGDRFQ6RPMENQ
kind: gotcha
title: 'jg-view tree root is canonical: compare paths against it canonicalised (macOS /var is /private/var)'
about:
- crates/jg-view/src/**
links: []
supersedes: []
by:
  agent: a95
  task: ci-macos-filesel
  branch: master
created: 2026-12-31T14:04:38Z
---

app.rs canonicalises the root and Tree rows carry canonical paths. Any path from outside (tempdir in tests, user input) may be spelled through a symlink, so starts_with/== against tree paths fails on macOS. Tree::reveal falls back to canonicalize(); tests should compare with bin.canonicalize(), not the raw tempdir path.

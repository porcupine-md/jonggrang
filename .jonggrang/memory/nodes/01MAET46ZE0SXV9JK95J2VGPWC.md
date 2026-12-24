---
id: 01MAET46ZE0SXV9JK95J2VGPWC
kind: decision
title: 'Viewer syntaxes are compiled by jg-view/build.rs: syntect defaults + syntaxes/*.sublime-syntax'
about:
- crates/jg-view/**
links: []
supersedes: []
by:
  agent: worker-1
  task: view-syntax
  branch: master
created: 2026-12-22T12:02:56Z
---

Tradeoff: +29.5 KB release binary (42,208,672 → 42,238,232 bytes); the combined dump replaces syntect's bundled one (runtime syntect has no default-syntaxes feature), and a build-dep syntect with yaml-load (yaml-rust) adds ~1s to clean builds. two-face was rejected: ~980 KB dump (+~600 KB). To add a language drop a syntect-compatible .sublime-syntax (no ST4 `extends`) plus its license into crates/jg-view/syntaxes/ and note the source in syntaxes/README.

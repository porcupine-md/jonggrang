---
id: 01MAHFBGNBRHE9GKQRNAPNXXSX
kind: gotcha
title: 'Tests of ancestor identity must pin JG_ROOT: cargo test runs under a real agent of this repo'
about:
- crates/jg-cli/tests/**
- crates/jg-cli/src/pane.rs
links: []
supersedes: []
by:
  agent: a13
  task: mcp-ancestor-identity
  branch: master
created: 2026-12-23T12:52:24Z
---

The test process's own ancestors carry the live agent's JG_AGENT/JG_ROOT, so a 'no ancestor' test without JG_ROOT would adopt that agent via ancestor_context_any. Pass JG_ROOT=<tempdir> so only that project's ancestors count. Fake ancestors: `sh -c 'env -i "$@"; exit $?'` keeps sh as the parent (no exec optimisation).

---
id: 01MAFBTA9XH5K5V3TVBB9EC19X
kind: convention
title: Tests use "nosuch" as the invalid harness name, never a real harness
about:
- crates/**/tests/**
- crates/**/tests*.rs
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a7
  task: codex-adapter
  branch: master
created: 2026-12-22T17:12:06Z
---

Tests used "codex" as an unknown harness and broke in 8 places when codex became available. Use "nosuch". Derive harness counts from jg_hook::harness::KINDS, and loop over ALL specs with !available for stub checks.

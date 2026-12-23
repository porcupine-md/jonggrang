---
id: 01MAHFBSYZSV6XQ81JNF4AVBTM
kind: gotcha
title: Launch-only adapters refuse `install`; never loop install() over all of harness::KINDS
about:
- crates/jg-hook/tests/**
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a11
  task: harness-adapters-b
  branch: master
created: 2026-12-23T12:52:34Z
---

New adapters (qodercli, crush, kilo, copilot, …) have only Flags/Env strategies and their install returns an error. Tests or code that call harness::install for every KINDS entry must use the legacy set (claude, pi, codex, opencode); see LEGACY in tests/launch.rs.

---
id: 01MAG597AT7M7SF3H42AZ7PKZP
kind: decision
title: 'Project files from `jonggrang init` win: launch adds nothing when Spec.installed(root)'
about:
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/setup.rs
links: []
supersedes: []
by:
  agent: a6
  task: hook-launch
  branch: master
created: 2026-12-23T00:37:09Z
---

This repo commits .claude/settings.json, .mcp.json and .pi/extensions; passing launch flags too would make the harness load both and run every hook twice. Delete those project files to switch a project to launch-time hooks.

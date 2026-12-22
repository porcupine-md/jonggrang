---
id: 01MAFBCF7WN79PY029E3K3GRFH
kind: convention
title: A new harness is one module plus assets and tests, then available = true
about:
- crates/jg-hook/src/harness/**
- crates/jg-hook/assets/**
- crates/jg-hook/tests/**
links: []
supersedes: []
by:
  agent: a8
  task: harness-scaffold
  branch: master
created: 2026-12-22T17:04:33Z
---

Edit only crates/jg-hook/src/harness/<kind>.rs, crates/jg-hook/assets/<kind>* and crates/jg-hook/tests/<kind>*.rs. Spec fields: name, available, Tools::{Mcp,Extension} { prefix }, Color, skill_note (leading space), launch_args(yolo), skill_prompt_flag, normalize, render, install. Do not add match arms in the CLI, MCP schemas or hook dispatcher.

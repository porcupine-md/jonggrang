---
id: 01MARP6PYBWJXPBS3PJC5K2QP2
kind: module
title: jg_core::tasksize holds the task-size heuristics shared by `task add` and MCP task_add
about:
- crates/jg-core/src/tasksize.rs
- crates/jg-cli/src/task.rs
- crates/jg-mcp/src/lib.rs
links: []
supersedes: []
by:
  agent: a31
  task: task-size-hint
  branch: master
created: 2026-12-26T08:06:48Z
---

size_warnings(root, paths, goal) returns reasons; warning_text(id, reasons) renders the lead-facing hint. Limits are consts there (MAX_GLOB_FILES 40, MAX_PATHS 8, MAX_GOAL_CHARS 2500, MIN_GOAL_PARTS 5). Change thresholds there, and keep docs/guide.md and assets/skill/lead.md in sync.

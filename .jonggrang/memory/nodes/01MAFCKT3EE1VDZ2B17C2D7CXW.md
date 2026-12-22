---
id: 01MAFCKT3EE1VDZ2B17C2D7CXW
kind: fact
title: opencode's multi-file patch is still a synthetic Bash command, not file_paths
about:
- crates/jg-hook/src/harness/opencode.rs
links: []
supersedes: []
by:
  agent: a7
  task: multi-path-guard
  branch: master
created: 2026-12-22T17:26:02Z
---

Codex moved to file_paths in multi-path-guard. opencode.rs still presents a multi-file patch as Bash, so it is guarded only after it runs. Switch it to file_paths the same way to get the pre-run check.

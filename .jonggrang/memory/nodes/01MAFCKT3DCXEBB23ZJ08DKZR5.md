---
id: 01MAFCKT3DCXEBB23ZJ08DKZR5
kind: convention
title: Multi-file edits go in HookInput.file_paths; decide checks every path before the tool runs
about:
- crates/jg-hook/src/decide.rs
- crates/jg-proto/src/lib.rs
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a7
  task: multi-path-guard
  branch: master
created: 2026-12-22T17:26:02Z
---

A harness whose edit tool touches several files (Codex apply_patch) sets tool=Edit/Write, file_path=first path and file_paths=all paths. St::targets() returns file_paths when non-empty, for any tool (a shell heredoc apply_patch is Bash plus file_paths), else an edit's file_path. lease_guard runs two passes: check every path, then extend and record. One foreign path denies the whole call and leaves no lease or base behind. New struct literals of HookInput need `file_paths: Vec::new()`.
